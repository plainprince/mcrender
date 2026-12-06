//! Vanilla 1.20.1's world menus: `SelectWorldScreen`, `JoinMultiplayerScreen`
//! and `CreateWorldScreen`.
//!
//! Geometry is read from the 1.20.1 client itself (`javap -c` on the cached
//! `client-1.20.1.jar`), not from screenshots:
//!
//! * Select World: title centred at `y = 8`, an empty 200x20 search box
//!   at `(width/2 - 100, 22)` (`selectWorld.search` is the box's
//!   narration label, not a drawn hint), the world list from `y = 48` to
//!   `height - 64`, drawn in the same section wash and 2 px separators as
//!   the options pages (`AbstractSelectionList`'s list bounds)
//!   with 36 px rows behind a 13 px header, and six 20 px buttons: 150 px
//!   wide at `height - 52` and 72 px wide at `height - 28`.
//! * Play Multiplayer: title centred at `y = 20`, the server list from
//!   `y = 32` to `height - 64` (same section chrome), and two footer rows
//!   of 100 px and 74 px buttons (308 px wide with vanilla's 4 px gaps).
//! * Create New World: 26.3's 24 px `MenuTabBar` across the top (Game,
//!   World, More) and two 150 px footer buttons. Each tab's grid is aligned
//!   at one sixth of the body, like `GridLayoutTab.doLayout`; the Game grid
//!   has the labelled 208 px name box and three 210 px cycles, the World grid
//!   two 150 px cells beside the labelled 308 px seed box and two 310 px
//!   cycles, and the More grid three 210 px buttons.
//!
//! The name and seed boxes are 26.3 `EditBox`es: the `widget/text_field`
//! sprite, a 4 px text inset, a blinking caret and a hint while empty.
//!
//! The lists start empty, exactly like a first launch: vanilla draws no rows
//! and no placeholder text until a level or server exists, and every row
//! button stays in its disabled sprite (the ones that need a selection), just
//! as `SelectWorldScreen.updateButtonStatus` and its multiplayer counterpart
//! do.

use std::sync::Arc;

use crate::assets::Assets;
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::menu::{self, Action, ScreenId};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{self, ButtonState, Hit, Widgets};
use crate::gui::{Rect, Ui};

const WHITE: u32 = 0xFFFF_FFFF;
const HINT: u32 = 0xFF55_5555;
/// `EditBox.DEFAULT_TEXT_COLOR`.
const TEXT: u32 = 0xFFE0_E0E0;

/// `AbstractSelectionList`: rows scroll half a row per wheel notch.
const SCROLL_STEP: i32 = 18;
const ROW_HEIGHT: i32 = 36;
/// `(int)(9 * 1.5)`: vanilla's list header.
const HEADER_HEIGHT: i32 = 13;
const BUTTON_HEIGHT: i32 = 20;
const SEARCH_WIDTH: i32 = 200;
const SEARCH_TOP: i32 = 22;

const SELECT_TITLE_Y: i32 = 8;
const SELECT_LIST_TOP: i32 = 48;
const SELECT_LIST_BOTTOM_GAP: i32 = 64;

/// 26.3 `JoinMultiplayerScreen` is a `HeaderAndFooterLayout(screen, 33, 60)`:
/// the title is centred in the 33 px header (y = 12), the server list fills the
/// contents (`height - 33 - 60`) from the header's bottom edge, and the two
/// 308 px button rows sit in the 60 px footer.
const MULTIPLAYER_TITLE_Y: i32 = 12;
const MULTIPLAYER_LIST_TOP: i32 = 33;
const MULTIPLAYER_LIST_BOTTOM_GAP: i32 = 60;
/// Vanilla's two footer rows are 308 px wide: three 100 px buttons or four
/// 74 px buttons with 4 px gaps.
const MULTIPLAYER_ROW_WIDTH: i32 = 308;

const LABEL_HEIGHT: i32 = 9;
const LABEL_GAP: i32 = 4;
const ROW_GAP: i32 = 8;
const GAME_LAYOUT_HEIGHT: i32 = 33 + ROW_GAP + 20 + ROW_GAP + 20 + ROW_GAP + 20;
// Type|Customize row, seed group, then the two-row 310 px `SwitchGrid`.
const WORLD_LAYOUT_HEIGHT: i32 = 20 + ROW_GAP + 33 + ROW_GAP + 48;
const MORE_LAYOUT_HEIGHT: i32 = 20 + ROW_GAP + 20 + ROW_GAP + 20;

/// Ids of the Select World buttons, in the order `init` adds them.
const SELECT_ID: u32 = 0;
const CREATE_ID: u32 = 1;
const EDIT_ID: u32 = 2;
const DELETE_ID: u32 = 3;
const RECREATE_ID: u32 = 4;
const CANCEL_ID: u32 = 5;

const MULTIPLAYER_JOIN_ID: u32 = 10;
const MULTIPLAYER_DIRECT_ID: u32 = 11;
const MULTIPLAYER_ADD_ID: u32 = 12;
const MULTIPLAYER_EDIT_ID: u32 = 13;
const MULTIPLAYER_DELETE_ID: u32 = 14;
const MULTIPLAYER_REFRESH_ID: u32 = 15;
const MULTIPLAYER_CANCEL_ID: u32 = 16;

const CREATE_TAB_BASE: u32 = 20;
const CREATE_GAME_MODE_ID: u32 = 23;
const CREATE_DIFFICULTY_ID: u32 = 24;
const CREATE_CHEATS_ID: u32 = 25;
const CREATE_WORLD_TYPE_ID: u32 = 26;
const CREATE_CUSTOMIZE_ID: u32 = 27;
const CREATE_MAP_FEATURES_ID: u32 = 28;
const CREATE_BONUS_ID: u32 = 29;
const CREATE_GAME_RULES_ID: u32 = 30;
const CREATE_EXPERIMENTS_ID: u32 = 31;
const CREATE_DATA_PACKS_ID: u32 = 32;
pub const CREATE_NAME_ID: u32 = 33;
pub const CREATE_SEED_ID: u32 = 34;
const CREATE_CREATE_ID: u32 = 40;
const CREATE_CANCEL_ID: u32 = 41;

/// `SelectWorldScreen`'s list scroll. The list is empty until this renderer
/// can read saved levels, so it stays at zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectWorldState {
    pub scroll: i32,
}

/// `JoinMultiplayerScreen`'s list scroll, empty until servers can be stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MultiplayerState {
    pub scroll: i32,
}

/// The Create New World form. The values are vanilla's defaults: Survival,
/// Normal difficulty, no cheats, the default world type, structures on and no
/// bonus chest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWorldState {
    pub tab: usize,
    pub game_mode: usize,
    pub difficulty: usize,
    pub cheats: bool,
    pub world_type: usize,
    pub structures: bool,
    pub bonus_chest: bool,
    pub name: String,
    pub seed: String,
    /// Caret positions, in `char`s, for the two `EditBox`es.
    pub name_cursor: usize,
    pub seed_cursor: usize,
}

impl Default for CreateWorldState {
    fn default() -> Self {
        Self {
            tab: 0,
            game_mode: 0,
            difficulty: 2,
            cheats: false,
            world_type: 0,
            structures: true,
            bonus_chest: false,
            name: "New World".to_owned(),
            seed: String::new(),
            name_cursor: "New World".chars().count(),
            seed_cursor: 0,
        }
    }
}

/// The three tab titles, in `init` order: Game, World, More.
const CREATE_TABS: [&str; 3] = [
    "createWorld.tab.game.title",
    "createWorld.tab.world.title",
    "createWorld.tab.more.title",
];
const GAME_MODES: [&str; 3] = [
    "selectWorld.gameMode.survival",
    "selectWorld.gameMode.hardcore",
    "selectWorld.gameMode.creative",
];
const DIFFICULTIES: [&str; 4] = [
    "options.difficulty.peaceful",
    "options.difficulty.easy",
    "options.difficulty.normal",
    "options.difficulty.hard",
];
const WORLD_TYPES: [&str; 5] = [
    // 26.3's `WorldPresets.NORMAL` is titled `generator.minecraft.normal`
    // ("Default"); the legacy `selectWorld.mapType.normal` key says "Normal".
    "generator.minecraft.normal",
    "generator.minecraft.flat",
    "generator.minecraft.large_biomes",
    "generator.minecraft.amplified",
    "generator.minecraft.single_biome_surface",
];

/// `WorldCreationUiState.getPresetEditor`: only the flat and single-biome
/// world types carry a preset editor, which is what enables Customize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeKind {
    /// `CreateFlatWorldScreen`: the superflat layer editor.
    Flat,
    /// `CreateBuffetWorldScreen`: the single-biome picker.
    SingleBiome,
}

pub fn customize_kind(world_type: usize) -> Option<CustomizeKind> {
    match world_type {
        1 => Some(CustomizeKind::Flat),
        4 => Some(CustomizeKind::SingleBiome),
        _ => None,
    }
}

fn list_rect(ui: Ui, top: i32, bottom_gap: i32) -> Rect {
    Rect::new(0, top, ui.width, (ui.height - bottom_gap - top).max(0))
}

/// `AbstractSelectionList.getMaxScroll`: 4 px top padding plus the header
/// plus every 36 px row, less the visible list height.
fn max_scroll(ui: Ui, rows: usize, top: i32, bottom_gap: i32) -> i32 {
    let content = 4 + HEADER_HEIGHT + rows as i32 * ROW_HEIGHT;
    (content - list_rect(ui, top, bottom_gap).h).max(0)
}

pub fn select_world_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let center = ui.width / 2;
    let mut widgets = Widgets::new();
    // The first two buttons sit on the row above the four list-dependent
    // ones, at `width/2 - 154` and `width/2 + 4`, 150 px wide each.
    widgets.disabled_button(
        Rect::new(center - 154, ui.height - 52, 150, BUTTON_HEIGHT),
        assets.text("selectWorld.select"),
        SELECT_ID,
    );
    widgets.button(
        Rect::new(center + 4, ui.height - 52, 150, BUTTON_HEIGHT),
        assets.text("selectWorld.create"),
        CREATE_ID,
    );
    // With no selected world every list button is disabled, exactly like
    // `updateButtonStatus` with an empty list.
    widgets.disabled_button(
        Rect::new(center - 154, ui.height - 28, 72, BUTTON_HEIGHT),
        assets.text("selectWorld.edit"),
        EDIT_ID,
    );
    widgets.disabled_button(
        Rect::new(center - 76, ui.height - 28, 72, BUTTON_HEIGHT),
        assets.text("selectWorld.delete"),
        DELETE_ID,
    );
    widgets.disabled_button(
        Rect::new(center + 4, ui.height - 28, 72, BUTTON_HEIGHT),
        assets.text("selectWorld.recreate"),
        RECREATE_ID,
    );
    widgets.button(
        Rect::new(center + 82, ui.height - 28, 72, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        CANCEL_ID,
    );
    widgets
}

pub fn render_select_world(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("selectWorld.title"),
        ui.width / 2,
        SELECT_TITLE_Y,
        WHITE,
        true,
    );
    draw_search(&mut painter, assets, ui);
    // `AbstractSelectionList` draws its section over the list's bounds, from
    // the list's first row to `height - 64`.
    menu::draw_list_chrome(
        &mut painter,
        assets,
        ui,
        SELECT_LIST_TOP,
        ui.height - SELECT_LIST_BOTTOM_GAP,
    );
    // `WorldSelectionList` draws no rows and no placeholder while no level
    // exists, and its scrollbar only appears when the rows overflow.
    select_world_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

pub fn click_select_world(assets: &Assets, ui: Ui, mouse: (i32, i32), focus: &mut Option<u32>) -> Action {
    let Some(Hit::Click(id)) = select_world_widgets(assets, ui).hit(mouse) else {
        return Action::None;
    };
    *focus = Some(id);
    match id {
        CREATE_ID => Action::Push(ScreenId::CreateWorld),
        CANCEL_ID => Action::Pop,
        _ => Action::None,
    }
}

pub fn scroll_select_world(ui: Ui, state: &mut SelectWorldState, direction: f32) -> bool {
    let max = max_scroll(ui, 0, SELECT_LIST_TOP, SELECT_LIST_BOTTOM_GAP);
    let dest = state.scroll - direction.signum() as i32 * SCROLL_STEP;
    state.scroll = dest.clamp(0, max);
    false
}

pub fn multiplayer_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let center = ui.width / 2;
    let left = center - MULTIPLAYER_ROW_WIDTH / 2;
    let mut widgets = Widgets::new();
    // Join Server, Direct Connection, Add Server: 100 px each, 4 px apart.
    widgets.disabled_button(
        Rect::new(left, ui.height - 52, 100, BUTTON_HEIGHT),
        assets.text("selectServer.select"),
        MULTIPLAYER_JOIN_ID,
    );
    widgets.button(
        Rect::new(left + 104, ui.height - 52, 100, BUTTON_HEIGHT),
        assets.text("selectServer.direct"),
        MULTIPLAYER_DIRECT_ID,
    );
    widgets.button(
        Rect::new(left + 208, ui.height - 52, 100, BUTTON_HEIGHT),
        assets.text("selectServer.add"),
        MULTIPLAYER_ADD_ID,
    );
    // Edit, Delete, Refresh, Cancel: 74 px each, 4 px apart.
    widgets.disabled_button(
        Rect::new(left, ui.height - 28, 74, BUTTON_HEIGHT),
        assets.text("selectServer.edit"),
        MULTIPLAYER_EDIT_ID,
    );
    widgets.disabled_button(
        Rect::new(left + 78, ui.height - 28, 74, BUTTON_HEIGHT),
        assets.text("selectServer.delete"),
        MULTIPLAYER_DELETE_ID,
    );
    widgets.button(
        Rect::new(left + 156, ui.height - 28, 74, BUTTON_HEIGHT),
        assets.text("selectServer.refresh"),
        MULTIPLAYER_REFRESH_ID,
    );
    widgets.button(
        Rect::new(left + 234, ui.height - 28, 74, BUTTON_HEIGHT),
        assets.text("gui.back"),
        MULTIPLAYER_CANCEL_ID,
    );
    widgets
}

pub fn render_multiplayer(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("multiplayer.title"),
        ui.width / 2,
        MULTIPLAYER_TITLE_Y,
        WHITE,
        true,
    );
    // `AbstractSelectionList` draws its section over the list's bounds, from
    // the list's first row to `height - 64`.
    menu::draw_list_chrome(
        &mut painter,
        assets,
        ui,
        MULTIPLAYER_LIST_TOP,
        ui.height - MULTIPLAYER_LIST_BOTTOM_GAP,
    );
    draw_lan_scanning(&mut painter, assets, ui);
    multiplayer_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

/// `ServerSelectionList.LANHeader`: the server list's first entry is the
/// `LoadingDotsWidget` that announces the LAN scan, centred on the list. The
/// label is the entry's message at the widget's 2 px text pad, and the four
/// frame `O o o` animation sits 15 px lower in grey (`-8355712`). Both
/// positions are measured from the 26.3 capture: the label's glyphs start at
/// `list top + 6` and the dots at `list top + 21`.
fn draw_lan_scanning(painter: &mut Painter, assets: &Assets, ui: Ui) {
    assets.font.draw_centered(
        painter,
        &assets.text("lanServer.scanning"),
        ui.width / 2,
        MULTIPLAYER_LIST_TOP + 6,
        WHITE,
        true,
    );
    assets.font.draw_centered(
        painter,
        loading_dots(),
        ui.width / 2,
        MULTIPLAYER_LIST_TOP + 21,
        0xFF80_8080,
        true,
    );
}

/// `LoadingDotsText.get`: `{"O o o", "o O o", "o o O", "o O o"}` on a 300 ms
/// interval, phased from the first frame the menu layer drew.
fn loading_dots() -> &'static str {
    use std::sync::OnceLock;
    use std::time::Instant;

    const FRAMES: [&str; 4] = ["O o o", "o O o", "o o O", "o O o"];
    static START: OnceLock<Instant> = OnceLock::new();
    let millis = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    FRAMES[(millis / 300 % FRAMES.len() as u64) as usize]
}

pub fn click_multiplayer(assets: &Assets, ui: Ui, mouse: (i32, i32), focus: &mut Option<u32>) -> Action {
    let Some(Hit::Click(id)) = multiplayer_widgets(assets, ui).hit(mouse) else {
        return Action::None;
    };
    *focus = Some(id);
    match id {
        MULTIPLAYER_DIRECT_ID => Action::MissingScreen("selectServer.direct"),
        MULTIPLAYER_ADD_ID => Action::MissingScreen("selectServer.add"),
        MULTIPLAYER_REFRESH_ID => Action::None,
        MULTIPLAYER_CANCEL_ID => Action::Pop,
        _ => Action::None,
    }
}

pub fn scroll_multiplayer(ui: Ui, state: &mut MultiplayerState, direction: f32) -> bool {
    let max = max_scroll(ui, 0, MULTIPLAYER_LIST_TOP, MULTIPLAYER_LIST_BOTTOM_GAP);
    let dest = state.scroll - direction.signum() as i32 * SCROLL_STEP;
    state.scroll = dest.clamp(0, max);
    false
}

/// The area a tab's layout is aligned in: below the tab row, above the footer.
fn tab_area(ui: Ui) -> (i32, i32) {
    (menu::TAB_ROW_HEIGHT, ui.height - menu::SUB_FOOTER)
}

/// `GridLayoutTab.doLayout` aligns its grid at 1/6 of the free body height.
fn align_top(ui: Ui, layout_height: i32) -> i32 {
    let (top, bottom) = tab_area(ui);
    top + ((bottom - top) - layout_height).max(0) / 6
}

fn game_top(ui: Ui) -> i32 {
    align_top(ui, GAME_LAYOUT_HEIGHT)
}

fn world_top(ui: Ui) -> i32 {
    align_top(ui, WORLD_LAYOUT_HEIGHT)
}

fn more_top(ui: Ui) -> i32 {
    align_top(ui, MORE_LAYOUT_HEIGHT)
}

/// `GameTab`'s `labeledElement`: `World Name` over the 208x20 edit box.
pub fn create_name_rect(ui: Ui) -> Rect {
    Rect::new(
        ui.width / 2 - 104,
        game_top(ui) + LABEL_HEIGHT + LABEL_GAP,
        208,
        20,
    )
}

/// `WorldTab`'s seed row: `Seed for the world generator` over the 308x20 box.
pub fn create_seed_rect(ui: Ui) -> Rect {
    // `WorldTab`'s seed group spans both 150 px columns and the 10 px gap
    // between them: 310 px starting at the grid's own left edge. The grid is
    // 310 px wide and centred, so the 308 px box starts one pixel inside it.
    Rect::new(
        ui.width / 2 - 155,
        world_top(ui) + 20 + ROW_GAP + LABEL_HEIGHT + LABEL_GAP,
        308,
        20,
    )
}

pub fn create_world_widgets(assets: &Assets, ui: Ui, state: &CreateWorldState) -> Widgets {
    let center = ui.width / 2;
    let mut widgets = Widgets::new();
    for (index, key) in CREATE_TABS.iter().enumerate() {
        widgets.tab(
            menu::tab_rect(ui, index, CREATE_TABS.len(), 0),
            assets.text(key),
            CREATE_TAB_BASE + index as u32,
            state.tab == index,
        );
    }
    match state.tab {
        0 => {
            // Game tab: the labelled world-name box, then three 210 px cycles.
            let top = game_top(ui);
            widgets.text_field(create_name_rect(ui), CREATE_NAME_ID);
            let row = top + LABEL_HEIGHT + LABEL_GAP + 20 + ROW_GAP;
            widgets.cycle(
                Rect::new(center - 105, row, 210, BUTTON_HEIGHT),
                assets.text("selectWorld.gameMode"),
                assets.text(GAME_MODES[state.game_mode]),
                CREATE_GAME_MODE_ID,
            );
            // Hardcore forces Hard difficulty and no commands; both cycles are
            // disabled until another game mode is selected.
            let hardcore = state.game_mode == 1;
            let difficulty = if hardcore { 3 } else { state.difficulty };
            let cheats = state.cheats && !hardcore;
            let difficulty_rect =
                Rect::new(center - 105, row + 20 + ROW_GAP, 210, BUTTON_HEIGHT);
            let cheats_rect =
                Rect::new(center - 105, row + 2 * (20 + ROW_GAP), 210, BUTTON_HEIGHT);
            if hardcore {
                widgets.disabled_cycle(
                    difficulty_rect,
                    assets.text("options.difficulty"),
                    assets.text(DIFFICULTIES[difficulty]),
                    CREATE_DIFFICULTY_ID,
                );
                widgets.disabled_cycle(
                    cheats_rect,
                    // 26.3's Create World labels the row `...allowCommands.new`
                    // ("Allow Commands"); the legacy key still says "Cheats".
                    assets.text("selectWorld.allowCommands.new"),
                    assets.text(if cheats { "options.on" } else { "options.off" }),
                    CREATE_CHEATS_ID,
                );
            } else {
                widgets.cycle(
                    difficulty_rect,
                    assets.text("options.difficulty"),
                    assets.text(DIFFICULTIES[difficulty]),
                    CREATE_DIFFICULTY_ID,
                );
                widgets.cycle(
                    cheats_rect,
                    assets.text("selectWorld.allowCommands.new"),
                    assets.text(if cheats { "options.on" } else { "options.off" }),
                    CREATE_CHEATS_ID,
                );
            }
            // `WorldOptionsScreen`: the game mode cycle explains itself, and
            // the two cycles Hardcore locks explain why they cannot change.
            if let Some(text) = assets.tooltip("options.worldOptions.game_mode.tooltip") {
                widgets.tooltip(CREATE_GAME_MODE_ID, text);
            }
            if hardcore {
                if let Some(text) =
                    assets.tooltip("options.worldOptions.difficulty.disabled.hardcore.tooltip")
                {
                    widgets.tooltip(CREATE_DIFFICULTY_ID, text);
                }
            }
            let commands = if hardcore {
                "options.worldOptions.allow_commands.disabled.tooltip"
            } else {
                "options.worldOptions.allow_commands.tooltip"
            };
            if let Some(text) = assets.tooltip(commands) {
                widgets.tooltip(CREATE_CHEATS_ID, text);
            }
        }
        1 => {
            // World tab: 310 px grid, two 150 px columns 10 px apart. The
            // type cycle and Customize button sit in the left column.
            let top = world_top(ui);
            // Two 150 px cells, 10 px apart, share the first grid row.
            widgets.cycle(
                Rect::new(center - 155, top, 150, BUTTON_HEIGHT),
                assets.text("selectWorld.mapType"),
                assets.text(WORLD_TYPES[state.world_type]),
                CREATE_WORLD_TYPE_ID,
            );
            // `WorldTab` enables Customize only while the selected world type
            // has a `PresetEditor`: Superflat and Single Biome. The other
            // types have no customization screen, so the button keeps the
            // disabled sprite and does not take clicks or Tab focus.
            let customize = Rect::new(center + 5, top, 150, BUTTON_HEIGHT);
            if customize_kind(state.world_type).is_some() {
                widgets.button(
                    customize,
                    assets.text("selectWorld.customizeType"),
                    CREATE_CUSTOMIZE_ID,
                );
            } else {
                widgets.disabled_button(
                    customize,
                    assets.text("selectWorld.customizeType"),
                    CREATE_CUSTOMIZE_ID,
                );
            }
            widgets.text_field(create_seed_rect(ui), CREATE_SEED_ID);
            // `SwitchGrid`: a 266 px label cell and a right-aligned 44 px
            // ON/OFF cycle. Its builder puts two zero-high spacer cells in row
            // 0 and uses `rowSpacing(4)`, so the first labelled row starts
            // 4 px below the layout top; the two 20 px rows follow.
            let switches = top + 20 + ROW_GAP + 33 + ROW_GAP + 4;
            widgets.button(
                Rect::new(center + 111, switches, 44, BUTTON_HEIGHT),
                assets.text(if state.structures { "options.on" } else { "options.off" }),
                CREATE_MAP_FEATURES_ID,
            );
            widgets.button(
                Rect::new(center + 111, switches + 24, 44, BUTTON_HEIGHT),
                assets.text(if state.bonus_chest { "options.on" } else { "options.off" }),
                CREATE_BONUS_ID,
            );
        }
        _ => {
            // More tab: Game Rules, Experiments, Data Packs.
            let top = more_top(ui);
            for (index, key) in ["selectWorld.gameRules", "selectWorld.experiments", "selectWorld.dataPacks"]
                .iter()
                .enumerate()
            {
                widgets.button(
                    Rect::new(center - 105, top + index as i32 * (20 + ROW_GAP), 210, BUTTON_HEIGHT),
                    assets.text(*key),
                    CREATE_GAME_RULES_ID + index as u32,
                );
            }
        }
    }
    // `HeaderAndFooterLayout`'s 33 px footer centres the 20 px button row:
    // `height - 33 + round((33 - 20) / 2)` is `height - 26`.
    widgets.button(
        Rect::new(center - 154, ui.height - 26, 150, BUTTON_HEIGHT),
        assets.text("selectWorld.create"),
        CREATE_CREATE_ID,
    );
    widgets.button(
        Rect::new(center + 4, ui.height - 26, 150, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        CREATE_CANCEL_ID,
    );
    widgets
}

// ---------------------------------------------------------------------------
// Create New World's sub-screens
// ---------------------------------------------------------------------------
//
// The pages behind the World tab's Customize button and the More tab's three
// buttons. Geometry is read from the 26.3 classes:
//
// * `CreateFlatWorldScreen`: a `HeaderAndFooterLayout(screen, 33, 64)` whose
//   33 px header centres the title, a full-width layer list in the contents and
//   a two-row footer (Remove Layer | Presets, then Done | Cancel).
// * `CreateBuffetWorldScreen`: a 40 px header (title over a 200x15 search box),
//   the biome list and a 33 px footer with Done | Cancel.
// * `AbstractGameRulesScreen`: a 36 px header (title over the 200x15
//   `gui.game_rule.search` box), a 24 px-row rule list grouped by category and
//   a 33 px footer with Done | Cancel.
// * `ExperimentsScreen`: the warning text over a 299 px-wide switch grid in a
//   130 px scroll area, with Done | Cancel in the 33 px footer.
// * `PackSelectionScreen` in its data-pack mode: the same 49 px header and two
//   200 px lists as the resource-pack page, titled `dataPack.title`.
// * `PresetFlatWorldScreen`: title at `y = 8`, the share label over a 20 px
//   export box, a list of nine built-in presets from `y = 80` to
//   `height - 37`, and Use Preset | Cancel at `height - 28`. Its rows are 24 px
//   and, like both customisation lists, 220 px wide and centred.
//
// The app opens them through `ScreenId::{Customize, Presets, GameRules,
// Experiments, DataPacks}`; Done and Cancel pop back to Create New World, and
// the presets page sits above the flat editor.

pub const CUSTOMIZE_REMOVE_LAYER_ID: u32 = 600;
pub const CUSTOMIZE_PRESETS_ID: u32 = 601;
pub const CUSTOMIZE_DONE_ID: u32 = 602;
pub const CUSTOMIZE_CANCEL_ID: u32 = 603;
pub const CUSTOMIZE_BIOME_SEARCH_ID: u32 = 604;

pub const GAME_RULES_SEARCH_ID: u32 = 610;
pub const GAME_RULES_DONE_ID: u32 = 611;
pub const GAME_RULES_CANCEL_ID: u32 = 612;

pub const EXPERIMENTS_DONE_ID: u32 = 620;
pub const EXPERIMENTS_CANCEL_ID: u32 = 621;

pub const DATA_PACKS_SEARCH_ID: u32 = 630;
pub const DATA_PACKS_OPEN_FOLDER_ID: u32 = 631;
pub const DATA_PACKS_DONE_ID: u32 = 632;

/// `MenuTabBar`-less pages share the footer-button geometry: 150 px wide, 8 px
/// apart, centred.
const SUB_BUTTON_WIDTH: i32 = 150;
const SUB_BUTTON_GAP: i32 = 8;
/// `HeaderAndFooterLayout.addTitleHeader` centres the 9 px title in 33 px.
const SUB_TITLE_Y: i32 = 12;

fn sub_footer_y(ui: Ui) -> i32 {
    // `HeaderAndFooterLayout` centres the 20 px row in its 33 px footer and
    // `FrameLayout` rounds the 6.5 px offset up: `height - 33 + 7`.
    ui.height - 33 + 7
}

fn sub_buttons(ui: Ui) -> (i32, i32) {
    let left = ui.width / 2 - (SUB_BUTTON_WIDTH * 2 + SUB_BUTTON_GAP) / 2;
    (left, left + SUB_BUTTON_WIDTH + SUB_BUTTON_GAP)
}

fn draw_underlined(
    painter: &mut Painter,
    assets: &Assets,
    text: &str,
    x: i32,
    y: i32,
    color: u32,
) {
    assets.font.draw_bold(painter, text, x, y, color, true);
    let width = assets.font.width_bold(text);
    painter.fill(&assets.white, Rect::new(x - 1, y + 8, width + 1, 1), color);
}

/// Plain underlined text. `CreateFlatWorldScreen.DetailsList`'s header is
/// underlined but never bold; the pack lists and game-rule categories are the
/// only headings vanilla styles both ways.
fn draw_plain_underlined(
    painter: &mut Painter,
    assets: &Assets,
    text: &str,
    x: i32,
    y: i32,
    color: u32,
) {
    assets.font.draw(painter, text, x, y, color, true);
    let width = assets.font.width(text);
    painter.fill(&assets.white, Rect::new(x - 1, y + 8, width + 1, 1), color);
}

/// The icon a `block.minecraft.*` / `item.minecraft.*` key renders as. Blocks
/// are cubes, `ItemRenderer` draws them through the GUI item transform; the rest
/// are the flat sprite.
enum ItemIcon {
    Block {
        top: &'static str,
        side: &'static str,
        /// Tint for the top face. `textures/block/grass_block_top` is greyscale
        /// and `BlockColors` multiplies it by the grass colour; with no level
        /// and no position that is `GrassColor.getDefaultColor()`, the grass
        /// colormap's centre pixel.
        tint: u32,
    },
    Sprite(&'static str),
}

impl ItemIcon {
    /// Texture of the face a preset's or layer row's slot shows.
    fn textures(&self) -> Option<(&'static str, &'static str, u32)> {
        match self {
            Self::Block { top, side, tint } => Some((top, side, *tint)),
            Self::Sprite(_) => None,
        }
    }
}

/// Texture of a `block.minecraft.*` / `item.minecraft.*` key. Every full cube
/// renders as an isometric cube; `short_grass` (a cross model) and `barrier`
/// stay flat.
fn item_icon(item: &str) -> Option<ItemIcon> {
    use ItemIcon::{Block, Sprite};
    let cube = |block: &'static str| Block {
        top: block,
        side: block,
        tint: WHITE,
    };
    Some(match item {
        "block.minecraft.grass_block" | "item.minecraft.grass_block" => Block {
            top: "textures/block/grass_block_top.png",
            side: "textures/block/grass_block_side.png",
            tint: 0xFF7C_BD6B,
        },
        "block.minecraft.dirt" => cube("textures/block/dirt.png"),
        "block.minecraft.bedrock" => cube("textures/block/bedrock.png"),
        "block.minecraft.stone" | "item.minecraft.stone" => cube("textures/block/stone.png"),
        "block.minecraft.deepslate" => cube("textures/block/deepslate.png"),
        "block.minecraft.gravel" => cube("textures/block/gravel.png"),
        "block.minecraft.water" => cube("textures/block/water_still.png"),
        "block.minecraft.snow" | "item.minecraft.snow" => cube("textures/block/snow.png"),
        "block.minecraft.sandstone" => Block {
            top: "textures/block/sandstone_top.png",
            side: "textures/block/sandstone.png",
            tint: WHITE,
        },
        "block.minecraft.sand" | "item.minecraft.sand" => cube("textures/block/sand.png"),
        "block.minecraft.cobblestone" => cube("textures/block/cobblestone.png"),
        "item.minecraft.water_bucket" => Sprite("textures/item/water_bucket.png"),
        "item.minecraft.short_grass" => Sprite("textures/block/short_grass.png"),
        "item.minecraft.feather" => Sprite("textures/item/feather.png"),
        "item.minecraft.redstone" => Sprite("textures/item/redstone.png"),
        "item.minecraft.barrier" => Sprite("textures/item/barrier.png"),
        // `minecraft:air` has no icon; the empty slot frame is the whole row.
        _ => return None,
    })
}

/// `PresetFlatWorldScreen.SLOT_SPRITE` and the detail rows draw an 18x18
/// `container/slot` frame at `origin + 1` and the item itself at
/// `origin + 2`, 16 px square.
fn draw_item_slot(painter: &mut Painter, assets: &Assets, origin: Rect, item: &str) {
    if let Some(slot) = assets
        .textures
        .texture("textures/gui/sprites/container/slot.png")
    {
        painter.rect(
            &slot,
            Rect::new(origin.x + 1, origin.y + 1, 18, 18),
            [0.0, 0.0, slot.width as f32, slot.height as f32],
            WHITE,
            Filter::Nearest,
        );
    }
    draw_item_icon(
        painter,
        assets,
        Rect::new(origin.x + 2, origin.y + 2, 16, 16),
        item,
    );
}

fn draw_item_icon(painter: &mut Painter, assets: &Assets, rect: Rect, item: &str) {
    let Some(icon) = item_icon(item) else {
        return;
    };
    if let Some((top, side, tint)) = icon.textures() {
        draw_block_cube(painter, assets, rect, top, side, tint);
        return;
    }
    let ItemIcon::Sprite(path) = icon else {
        return;
    };
    let Some(texture) = assets.textures.texture(path) else {
        return;
    };
    // Animated sprites (water) stack their frames vertically; the item pass
    // shows the first 16x16 frame.
    let src_w = texture.width.min(16) as f32;
    let src_h = texture.height.min(16) as f32;
    painter.rect(
        &texture,
        rect,
        [0.0, 0.0, src_w, src_h],
        WHITE,
        Filter::Nearest,
    );
}

/// A block item in the GUI: the item transform tilts the model so the top face
/// reads as a rhombus across the upper half of the icon and the two sides fill
/// the lower half. `ItemRenderer` renders items with diffuse lighting off, so
/// all three faces keep the sprite's own colours.
fn draw_block_cube(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    top: &'static str,
    side: &'static str,
    tint: u32,
) {
    let (Some(top_texture), Some(side_texture)) = (
        assets.textures.texture(top),
        assets.textures.texture(side),
    ) else {
        return;
    };
    let unit = rect.w as f32 / 16.0;
    let px = |u: f32| rect.x as f32 + u * unit;
    let py = |v: f32| rect.y as f32 + v * unit;
    // Animated sprites stack their frames vertically; the item pass shows the
    // first 16x16 frame, so the UVs stop there instead of stretching the stack
    // over one face.
    let uv = [
        [0.0, 0.0],
        [16.0 / top_texture.width as f32, 0.0],
        [16.0 / top_texture.width as f32, 16.0 / top_texture.height as f32],
        [0.0, 16.0 / top_texture.height as f32],
    ];
    // Top face.
    painter.textured(
        &top_texture,
        [
            [px(0.0), py(4.0)],
            [px(8.0), py(0.0)],
            [px(16.0), py(4.0)],
            [px(8.0), py(8.0)],
        ],
        uv,
        tint,
        Filter::Nearest,
    );
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    // Left side.
    painter.textured(
        &side_texture,
        [
            [px(0.0), py(4.0)],
            [px(8.0), py(8.0)],
            [px(8.0), py(16.0)],
            [px(0.0), py(12.0)],
        ],
        uv,
        WHITE,
        Filter::Nearest,
    );
    // Right side.
    painter.textured(
        &side_texture,
        [
            [px(8.0), py(8.0)],
            [px(16.0), py(4.0)],
            [px(16.0), py(12.0)],
            [px(8.0), py(16.0)],
        ],
        uv,
        WHITE,
        Filter::Nearest,
    );
}

/// `AbstractScrollArea.scrollerHeight`: `height * height / contentHeight`
/// truncated, clamped to 32 px and leaving an 8 px tail.
fn scrollbar_height(list_height: i32, content: i32) -> i32 {
    let content = content.max(1);
    let height = (list_height * list_height) / content;
    height.clamp(32, (list_height - 8).max(32))
}

/// The 6 px `widget/scroller_background` track and its `widget/scroller`
/// thumb, both six-pixel nine-slices with a 1 px border, placed beside the
/// rows: `getScrollbarPosition` is exactly eight pixels right of `getRowRight`.
fn draw_scrollbar(
    painter: &mut Painter,
    assets: &Assets,
    list: Rect,
    row_right: i32,
    scroll: i32,
    content: i32,
) {
    let max = (content - list.h).max(0);
    if max <= 0 || list.h <= 8 {
        return;
    }
    let track = Rect::new(row_right + 8, list.y, 6, list.h);
    painter.nine_slice(
        &assets.scroller_background,
        track,
        0.0,
        0.0,
        6,
        32,
        1,
        1,
        WHITE,
    );
    let thumb_h = scrollbar_height(list.h, content);
    let travel = (list.h - thumb_h).max(0);
    let thumb_y = track.y + scroll.clamp(0, max) * travel / max;
    painter.nine_slice(
        &assets.scroller,
        Rect::new(track.x, thumb_y, 6, thumb_h),
        0.0,
        0.0,
        6,
        32,
        1,
        1,
        WHITE,
    );
}

fn scroll_by(scroll: &mut i32, direction: f32, max: i32) {
    *scroll = (*scroll - direction.signum() as i32 * SCROLL_STEP).clamp(0, max);
}

/// `AbstractScrollArea.scrolling`: set while a list's scrollbar thumb is held,
/// with the pointer's last position so a drag can scale its movement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollDrag {
    pub active: bool,
    pub y: f64,
}

/// `AbstractScrollArea.isOverScrollbar`: the 6 px track that
/// `getScrollbarPosition` puts eight pixels right of the rows.
pub fn scrollbar_at(list: Rect, row_right: i32, content: i32, mouse: (i32, i32)) -> bool {
    if content <= list.h || list.h <= 8 {
        return false;
    }
    let x = row_right + 8;
    mouse.0 >= x
        && mouse.0 <= x + 6
        && mouse.1 >= list.y
        && mouse.1 < list.y + list.h
}

/// `AbstractScrollArea.mouseDragged`: a drag that leaves the list jumps to the
/// matching end, and inside it the scroll follows the pointer by as many pixels
/// of content as one pixel of track covers.
pub fn drag_scroll(
    scroll: &mut i32,
    drag: &mut ScrollDrag,
    list: Rect,
    content: i32,
    mouse_y: f64,
) {
    if !drag.active {
        return;
    }
    let max = (content - list.h).max(0);
    if max == 0 {
        drag.active = false;
        return;
    }
    if mouse_y < list.y as f64 {
        *scroll = 0;
    } else if mouse_y > (list.y + list.h) as f64 {
        *scroll = max;
    } else {
        let thumb = scrollbar_height(list.h, content);
        let travel = (list.h - thumb).max(1) as f64;
        let scale = (max as f64 / travel).max(1.0);
        let next = *scroll as f64 + (mouse_y - drag.y) * scale;
        *scroll = next.clamp(0.0, max as f64) as i32;
    }
    drag.y = mouse_y;
}

/// `AbstractScrollArea.onRelease`: dropping the button ends any thumb drag.
pub fn release_scroll_drags(
    customize: &mut CustomizeState,
    presets: &mut PresetsState,
    rules: &mut GameRulesState,
    experiments: &mut ExperimentsState,
    data_packs: &mut DataPacksState,
) {
    customize.layer_drag.active = false;
    customize.biome_drag.active = false;
    presets.drag.active = false;
    rules.drag.active = false;
    experiments.drag.active = false;
    data_packs.available_drag.active = false;
    data_packs.selected_drag.active = false;
}

// ---------------------------------------------------------------------------
// Customize (Superflat / Single Biome)
// ---------------------------------------------------------------------------

const CUSTOMIZE_FLAT_HEADER: i32 = 33;
const CUSTOMIZE_FLAT_FOOTER: i32 = 64;
const CUSTOMIZE_BIOME_HEADER: i32 = 40;
const CUSTOMIZE_BIOME_FOOTER: i32 = 33;
/// `CreateFlatWorldScreen.DetailsList`: 24 px layer rows behind a 13 px header
/// entry; `CreateBuffetWorldScreen.BiomeList`: 15 px biome rows.
const CUSTOMIZE_LAYER_ROW: i32 = 24;
const CUSTOMIZE_HEADER_ROW: i32 = 13;
const CUSTOMIZE_BIOME_ROW: i32 = 15;
const FIRST_ENTRY: i32 = 2;
const CONTENT_PAD: i32 = 2;
/// `AbstractSelectionList.getRowWidth`'s default: both customization lists are
/// full-width containers whose entries are 220 px rows centred on the screen.
const CUSTOMIZE_ROW_WIDTH: i32 = 220;

fn customize_row_x(ui: Ui) -> i32 {
    ui.width / 2 - CUSTOMIZE_ROW_WIDTH / 2
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatLayer {
    /// `block.minecraft.*` name of the layer's block.
    pub block: &'static str,
    pub height: i32,
}

/// Vanilla's default superflat preset, top layer first: one grass block, two
/// dirt blocks and the bedrock floor.
fn default_flat_layers() -> Vec<FlatLayer> {
    vec![
        FlatLayer {
            block: "block.minecraft.grass_block",
            height: 1,
        },
        FlatLayer {
            block: "block.minecraft.dirt",
            height: 2,
        },
        FlatLayer {
            block: "block.minecraft.bedrock",
            height: 1,
        },
    ]
}

/// Every biome 26.3 ships, already in the order `BiomeList` shows them.
const BIOMES: &[&str] = &[
    "biome.minecraft.badlands",
    "biome.minecraft.bamboo_jungle",
    "biome.minecraft.basalt_deltas",
    "biome.minecraft.beach",
    "biome.minecraft.birch_forest",
    "biome.minecraft.cherry_grove",
    "biome.minecraft.cold_ocean",
    "biome.minecraft.crimson_forest",
    "biome.minecraft.dappled_forest",
    "biome.minecraft.dark_forest",
    "biome.minecraft.deep_cold_ocean",
    "biome.minecraft.deep_dark",
    "biome.minecraft.deep_frozen_ocean",
    "biome.minecraft.deep_lukewarm_ocean",
    "biome.minecraft.deep_ocean",
    "biome.minecraft.desert",
    "biome.minecraft.dripstone_caves",
    "biome.minecraft.end_barrens",
    "biome.minecraft.end_highlands",
    "biome.minecraft.end_midlands",
    "biome.minecraft.eroded_badlands",
    "biome.minecraft.flower_forest",
    "biome.minecraft.forest",
    "biome.minecraft.frozen_ocean",
    "biome.minecraft.frozen_peaks",
    "biome.minecraft.frozen_river",
    "biome.minecraft.grove",
    "biome.minecraft.ice_spikes",
    "biome.minecraft.jagged_peaks",
    "biome.minecraft.jungle",
    "biome.minecraft.lukewarm_ocean",
    "biome.minecraft.lush_caves",
    "biome.minecraft.mangrove_swamp",
    "biome.minecraft.meadow",
    "biome.minecraft.mushroom_fields",
    "biome.minecraft.nether_wastes",
    "biome.minecraft.ocean",
    "biome.minecraft.old_growth_birch_forest",
    "biome.minecraft.old_growth_pine_taiga",
    "biome.minecraft.old_growth_spruce_taiga",
    "biome.minecraft.pale_garden",
    "biome.minecraft.plains",
    "biome.minecraft.river",
    "biome.minecraft.savanna",
    "biome.minecraft.savanna_plateau",
    "biome.minecraft.small_end_islands",
    "biome.minecraft.snowy_beach",
    "biome.minecraft.snowy_plains",
    "biome.minecraft.snowy_slopes",
    "biome.minecraft.snowy_taiga",
    "biome.minecraft.soul_sand_valley",
    "biome.minecraft.sparse_jungle",
    "biome.minecraft.stony_peaks",
    "biome.minecraft.stony_shore",
    "biome.minecraft.sulfur_caves",
    "biome.minecraft.sunflower_plains",
    "biome.minecraft.swamp",
    "biome.minecraft.taiga",
    "biome.minecraft.the_end",
    "biome.minecraft.the_void",
    "biome.minecraft.warm_ocean",
    "biome.minecraft.warped_forest",
    "biome.minecraft.windswept_forest",
    "biome.minecraft.windswept_gravelly_hills",
    "biome.minecraft.windswept_hills",
    "biome.minecraft.windswept_savanna",
    "biome.minecraft.wooded_badlands",
];

#[derive(Clone, Debug, PartialEq)]
pub struct CustomizeState {
    /// Superflat layers, top first, like `DetailsList`'s reversed layer list.
    pub layers: Vec<FlatLayer>,
    pub selected_layer: Option<usize>,
    pub layer_scroll: i32,
    /// Index into [`BIOMES`]; vanilla starts on the generator's own biome.
    pub biome: usize,
    pub biome_search: String,
    pub biome_scroll: i32,
    /// Set while a list's scrollbar thumb is held, like
    /// `AbstractScrollArea.scrolling`.
    pub layer_drag: ScrollDrag,
    pub biome_drag: ScrollDrag,
}

impl Default for CustomizeState {
    fn default() -> Self {
        Self {
            layers: default_flat_layers(),
            selected_layer: None,
            layer_scroll: 0,
            biome: BIOMES
                .iter()
                .position(|key| *key == "biome.minecraft.plains")
                .unwrap_or(0),
            biome_search: String::new(),
            biome_scroll: 0,
            layer_drag: ScrollDrag::default(),
            biome_drag: ScrollDrag::default(),
        }
    }
}

fn customize_header(kind: CustomizeKind) -> i32 {
    match kind {
        CustomizeKind::Flat => CUSTOMIZE_FLAT_HEADER,
        CustomizeKind::SingleBiome => CUSTOMIZE_BIOME_HEADER,
    }
}

fn customize_footer(kind: CustomizeKind) -> i32 {
    match kind {
        CustomizeKind::Flat => CUSTOMIZE_FLAT_FOOTER,
        CustomizeKind::SingleBiome => CUSTOMIZE_BIOME_FOOTER,
    }
}

pub fn customize_list_rect(ui: Ui, kind: CustomizeKind) -> Rect {
    let top = customize_header(kind);
    Rect::new(
        0,
        top,
        ui.width,
        (ui.height - customize_footer(kind) - top).max(0),
    )
}

fn layer_row_top(ui: Ui, index: usize, scroll: i32) -> i32 {
    customize_list_rect(ui, CustomizeKind::Flat).y
        + FIRST_ENTRY
        + CUSTOMIZE_HEADER_ROW
        + index as i32 * CUSTOMIZE_LAYER_ROW
        - scroll
}

fn max_layer_scroll(ui: Ui, state: &CustomizeState) -> i32 {
    let content = FIRST_ENTRY + CUSTOMIZE_HEADER_ROW + state.layers.len() as i32 * CUSTOMIZE_LAYER_ROW;
    (content - customize_list_rect(ui, CustomizeKind::Flat).h).max(0)
}

fn layer_at(ui: Ui, state: &CustomizeState, mouse: (i32, i32)) -> Option<usize> {
    let list = customize_list_rect(ui, CustomizeKind::Flat);
    let row_x = customize_row_x(ui);
    if !list.contains(mouse.0, mouse.1)
        || mouse.0 < row_x
        || mouse.0 >= row_x + CUSTOMIZE_ROW_WIDTH
    {
        return None;
    }
    for index in 0..state.layers.len() {
        let top = layer_row_top(ui, index, state.layer_scroll);
        if mouse.1 >= top && mouse.1 < top + CUSTOMIZE_LAYER_ROW {
            return Some(index);
        }
    }
    None
}

fn biome_row_top(ui: Ui, index: usize, scroll: i32) -> i32 {
    customize_list_rect(ui, CustomizeKind::SingleBiome).y
        + FIRST_ENTRY
        + index as i32 * CUSTOMIZE_BIOME_ROW
        - scroll
}

/// The biome rows whose localized name contains the search text, in the same
/// order `BiomeList.filterEntries` sorts them.
fn filtered_biomes(assets: &Assets, state: &CustomizeState) -> Vec<usize> {
    let query = state.biome_search.trim().to_lowercase();
    BIOMES
        .iter()
        .enumerate()
        .filter(|(_, key)| query.is_empty() || assets.text(key).to_lowercase().contains(&query))
        .map(|(index, _)| index)
        .collect()
}

fn max_biome_scroll(ui: Ui, assets: &Assets, state: &CustomizeState) -> i32 {
    let content = FIRST_ENTRY + filtered_biomes(assets, state).len() as i32 * CUSTOMIZE_BIOME_ROW;
    (content - customize_list_rect(ui, CustomizeKind::SingleBiome).h).max(0)
}

/// `ObjectSelectionList.setSelected` scrolls the freshly selected entry just
/// far enough into view (`scrollToEntry`), so the editor opens with Plains —
/// the generator's own biome, forty rows down — on screen.
pub fn initial_biome_scroll(ui: Ui) -> i32 {
    let list = customize_list_rect(ui, CustomizeKind::SingleBiome);
    let index = BIOMES
        .iter()
        .position(|key| *key == "biome.minecraft.plains")
        .unwrap_or(0) as i32;
    let entry_y = list.y + FIRST_ENTRY + index * CUSTOMIZE_BIOME_ROW;
    // `scrollToEntry`: the space left under the entry, two pixels of padding
    // included, is what the list scrolls by.
    let below = (list.y + list.h) - entry_y - CUSTOMIZE_BIOME_ROW - FIRST_ENTRY;
    let content = FIRST_ENTRY + BIOMES.len() as i32 * CUSTOMIZE_BIOME_ROW;
    if below < 0 {
        (-below).clamp(0, (content - list.h).max(0))
    } else {
        0
    }
}

fn layer_content(state: &CustomizeState) -> i32 {
    FIRST_ENTRY + CUSTOMIZE_HEADER_ROW + state.layers.len() as i32 * CUSTOMIZE_LAYER_ROW
}

fn biome_content(assets: &Assets, state: &CustomizeState) -> i32 {
    FIRST_ENTRY + filtered_biomes(assets, state).len() as i32 * CUSTOMIZE_BIOME_ROW
}

/// Both editors are `AbstractSelectionList`s, so their scrollbars sit eight
/// pixels right of the 220 px rows rather than at the container's edge.
pub fn layer_scrollbar_at(ui: Ui, state: &CustomizeState, mouse: (i32, i32)) -> bool {
    scrollbar_at(
        customize_list_rect(ui, CustomizeKind::Flat),
        customize_row_x(ui) + CUSTOMIZE_ROW_WIDTH,
        layer_content(state),
        mouse,
    )
}

pub fn biome_scrollbar_at(
    assets: &Assets,
    ui: Ui,
    state: &CustomizeState,
    mouse: (i32, i32),
) -> bool {
    scrollbar_at(
        customize_list_rect(ui, CustomizeKind::SingleBiome),
        customize_row_x(ui) + CUSTOMIZE_ROW_WIDTH,
        biome_content(assets, state),
        mouse,
    )
}

/// `AbstractScrollArea.mouseDragged` for the editor's list.
pub fn drag_customize(
    assets: &Assets,
    ui: Ui,
    kind: CustomizeKind,
    state: &mut CustomizeState,
    mouse_y: f64,
) {
    match kind {
        CustomizeKind::Flat => {
            let content = layer_content(state);
            drag_scroll(
                &mut state.layer_scroll,
                &mut state.layer_drag,
                customize_list_rect(ui, CustomizeKind::Flat),
                content,
                mouse_y,
            )
        }
        CustomizeKind::SingleBiome => {
            let content = biome_content(assets, state);
            drag_scroll(
                &mut state.biome_scroll,
                &mut state.biome_drag,
                customize_list_rect(ui, CustomizeKind::SingleBiome),
                content,
                mouse_y,
            )
        }
    }
}

fn biome_at(assets: &Assets, ui: Ui, state: &CustomizeState, mouse: (i32, i32)) -> Option<usize> {
    let list = customize_list_rect(ui, CustomizeKind::SingleBiome);
    let row_x = customize_row_x(ui);
    if !list.contains(mouse.0, mouse.1)
        || mouse.0 < row_x
        || mouse.0 >= row_x + CUSTOMIZE_ROW_WIDTH
    {
        return None;
    }
    filtered_biomes(assets, state)
        .into_iter()
        .enumerate()
        .find_map(|(row, biome)| {
            let top = biome_row_top(ui, row, state.biome_scroll);
            (mouse.1 >= top && mouse.1 < top + CUSTOMIZE_BIOME_ROW).then_some(biome)
        })
}

pub fn customize_widgets(
    assets: &Assets,
    ui: Ui,
    kind: CustomizeKind,
    state: &CustomizeState,
) -> Widgets {
    let (left, right) = sub_buttons(ui);
    let mut widgets = Widgets::new();
    match kind {
        CustomizeKind::Flat => {
            // `CreateFlatWorldScreen.init`: a vertical footer (4 px spacing)
            // holding a Remove Layer | Presets row and a Done | Cancel row.
            let top = ui.height - CUSTOMIZE_FLAT_FOOTER + 10;
            let remove = Rect::new(left, top, SUB_BUTTON_WIDTH, BUTTON_HEIGHT);
            if state.selected_layer.is_some() {
                widgets.button(
                    remove,
                    assets.text("createWorld.customize.flat.removeLayer"),
                    CUSTOMIZE_REMOVE_LAYER_ID,
                );
            } else {
                widgets.disabled_button(
                    remove,
                    assets.text("createWorld.customize.flat.removeLayer"),
                    CUSTOMIZE_REMOVE_LAYER_ID,
                );
            }
            widgets.button(
                Rect::new(right, top, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
                assets.text("createWorld.customize.presets"),
                CUSTOMIZE_PRESETS_ID,
            );
            widgets.button(
                Rect::new(left, top + 24, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
                assets.text("gui.done"),
                CUSTOMIZE_DONE_ID,
            );
            widgets.button(
                Rect::new(right, top + 24, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
                assets.text("gui.cancel"),
                CUSTOMIZE_CANCEL_ID,
            );
        }
        CustomizeKind::SingleBiome => {
            // `CreateBuffetWorldScreen`: the 200x15 search box sits under the
            // title in the header, the list fills the contents. Both are one
            // pixel down and left of the header's fractional centring.
            widgets.text_field(
                Rect::new(ui.width / 2 - 101, 19, 200, 15),
                CUSTOMIZE_BIOME_SEARCH_ID,
            );
            let y = sub_footer_y(ui);
            widgets.button(
                Rect::new(left, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
                assets.text("gui.done"),
                CUSTOMIZE_DONE_ID,
            );
            widgets.button(
                Rect::new(right, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
                assets.text("gui.cancel"),
                CUSTOMIZE_CANCEL_ID,
            );
        }
    }
    widgets
}

fn height_label(assets: &Assets, state: &CustomizeState, index: usize) -> String {
    let layer = &state.layers[index];
    let key = if index == 0 {
        "createWorld.customize.flat.layer.top"
    } else if index + 1 == state.layers.len() {
        "createWorld.customize.flat.layer.bottom"
    } else {
        "createWorld.customize.flat.layer"
    };
    assets.text(key).replace("%s", &layer.height.to_string())
}

fn draw_flat_details(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    state: &CustomizeState,
    mouse: (i32, i32),
) {
    let list = customize_list_rect(ui, CustomizeKind::Flat);
    let row_x = customize_row_x(ui);
    let content_x = row_x + CONTENT_PAD;
    let content_right = row_x + CUSTOMIZE_ROW_WIDTH - CONTENT_PAD;
    painter.push_clip(list);
    // The 13 px header entry scrolls with the rows: `Layer Material` left,
    // `Height` right, both inside the 220 px row rather than at the screen
    // edges (`getContentX` / `getContentRight`).
    let header_y = list.y + FIRST_ENTRY + CONTENT_PAD - state.layer_scroll;
    draw_plain_underlined(
        painter,
        assets,
        &assets.text("createWorld.customize.flat.tile"),
        content_x,
        header_y,
        WHITE,
    );
    let height = assets.text("createWorld.customize.flat.height");
    let width = assets.font.width(&height);
    draw_plain_underlined(
        painter,
        assets,
        &height,
        content_right - width,
        header_y,
        WHITE,
    );

    for index in 0..state.layers.len() {
        let top = layer_row_top(ui, index, state.layer_scroll);
        if top + CUSTOMIZE_LAYER_ROW < list.y || top > list.y + list.h {
            continue;
        }
        let content_y = top + CONTENT_PAD;
        if state.selected_layer == Some(index) {
            painter.fill(
                &assets.white,
                Rect::new(row_x, top, CUSTOMIZE_ROW_WIDTH, CUSTOMIZE_LAYER_ROW),
                0xFF80_8080,
            );
            painter.fill(
                &assets.white,
                Rect::new(
                    row_x + 1,
                    top + 1,
                    CUSTOMIZE_ROW_WIDTH - 2,
                    CUSTOMIZE_LAYER_ROW - 2,
                ),
                0xFF00_0000,
            );
        } else if mouse.0 >= row_x
            && mouse.0 < row_x + CUSTOMIZE_ROW_WIDTH
            && mouse.1 >= top
            && mouse.1 < top + CUSTOMIZE_LAYER_ROW
        {
            painter.fill(
                &assets.white,
                Rect::new(row_x, top, CUSTOMIZE_ROW_WIDTH, CUSTOMIZE_LAYER_ROW),
                0x18FF_FFFF,
            );
        }
        draw_item_slot(
            painter,
            assets,
            Rect::new(content_x, content_y, 18, 18),
            state.layers[index].block,
        );
        // `getContentYMiddle() - 4`: the 9 px text row centred in the 20 px
        // entry content.
        let text_y = top + CONTENT_PAD + (CUSTOMIZE_LAYER_ROW - 4) / 2 - 4;
        assets.font.draw(
            painter,
            &assets.text(state.layers[index].block),
            content_x + 23,
            text_y,
            WHITE,
            true,
        );
        let label = height_label(assets, state, index);
        assets.font.draw(
            painter,
            &label,
            content_right - assets.font.width(&label),
            text_y,
            WHITE,
            true,
        );
    }
    painter.pop_clip();
    let max = max_layer_scroll(ui, state);
    draw_scrollbar(
        painter,
        assets,
        list,
        row_x + CUSTOMIZE_ROW_WIDTH,
        state.layer_scroll,
        max + list.h,
    );
}

fn draw_biome_list(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    state: &CustomizeState,
    mouse: (i32, i32),
) {
    let list = customize_list_rect(ui, CustomizeKind::SingleBiome);
    let row_x = customize_row_x(ui);
    let content_x = row_x + CONTENT_PAD;
    painter.push_clip(list);
    for (row, biome) in filtered_biomes(assets, state).into_iter().enumerate() {
        let top = biome_row_top(ui, row, state.biome_scroll);
        if top + CUSTOMIZE_BIOME_ROW < list.y || top > list.y + list.h {
            continue;
        }
        if state.biome == biome {
            painter.fill(
                &assets.white,
                Rect::new(row_x, top, CUSTOMIZE_ROW_WIDTH, CUSTOMIZE_BIOME_ROW),
                0xFF80_8080,
            );
            painter.fill(
                &assets.white,
                Rect::new(
                    row_x + 1,
                    top + 1,
                    CUSTOMIZE_ROW_WIDTH - 2,
                    CUSTOMIZE_BIOME_ROW - 2,
                ),
                0xFF00_0000,
            );
        } else if mouse.0 >= row_x
            && mouse.0 < row_x + CUSTOMIZE_ROW_WIDTH
            && mouse.1 >= top
            && mouse.1 < top + CUSTOMIZE_BIOME_ROW
        {
            painter.fill(
                &assets.white,
                Rect::new(row_x, top, CUSTOMIZE_ROW_WIDTH, CUSTOMIZE_BIOME_ROW),
                0x18FF_FFFF,
            );
        }
        assets.font.draw(
            painter,
            &assets.text(BIOMES[biome]),
            content_x + 5,
            top + CONTENT_PAD + 2,
            WHITE,
            true,
        );
    }
    painter.pop_clip();
    let max = max_biome_scroll(ui, assets, state);
    draw_scrollbar(
        painter,
        assets,
        list,
        row_x + CUSTOMIZE_ROW_WIDTH,
        state.biome_scroll,
        max + list.h,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_customize(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    kind: CustomizeKind,
    state: &CustomizeState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
    let list = customize_list_rect(ui, kind);
    match kind {
        CustomizeKind::Flat => {
            assets.font.draw_centered(
                &mut painter,
                &assets.text("createWorld.customize.flat.title"),
                ui.width / 2,
                SUB_TITLE_Y,
                WHITE,
                true,
            );
            menu::draw_list_chrome(&mut painter, assets, ui, list.y, list.y + list.h);
            draw_flat_details(&mut painter, assets, ui, state, mouse);
        }
        CustomizeKind::SingleBiome => {
            // The 40 px header centres its 27 px stack, which the capture puts
            // one pixel below and left of a plain integer centre.
            assets.font.draw_centered(
                &mut painter,
                &assets.text("createWorld.customize.buffet.title"),
                ui.width / 2 - 1,
                7,
                WHITE,
                true,
            );
            let hint = assets.text("createWorld.customize.buffet.search");
            draw_text_field(
                &mut painter,
                assets,
                Rect::new(ui.width / 2 - 101, 19, 200, 15),
                &state.biome_search,
                Some(&hint),
                menu::SEARCH_HINT,
                true,
                focused == Some(CUSTOMIZE_BIOME_SEARCH_ID),
                state.biome_search.chars().count(),
            );
            menu::draw_list_chrome(&mut painter, assets, ui, list.y, list.y + list.h);
            draw_biome_list(&mut painter, assets, ui, state, mouse);
        }
    }
    customize_widgets(assets, ui, kind, state).render(&mut painter, assets, mouse, focused);
}

pub fn click_customize(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    kind: CustomizeKind,
    state: &mut CustomizeState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = customize_widgets(assets, ui, kind, state).hit(mouse) {
        *focus = Some(id);
        return match id {
            CUSTOMIZE_REMOVE_LAYER_ID => {
                let selected = state
                    .selected_layer
                    .take()
                    .filter(|index| *index < state.layers.len());
                if let Some(index) = selected {
                    state.layers.remove(index);
                    state.layer_scroll = state
                        .layer_scroll
                        .clamp(0, max_layer_scroll(ui, state));
                }
                Action::None
            }
            CUSTOMIZE_PRESETS_ID => Action::Push(ScreenId::Presets),
            CUSTOMIZE_DONE_ID | CUSTOMIZE_CANCEL_ID => Action::Pop,
            _ => Action::None,
        };
    }
    match kind {
        CustomizeKind::Flat => {
            // A press on the 6 px track starts a thumb drag, like every other
            // list's scrollbar.
            if layer_scrollbar_at(ui, state, mouse) {
                *focus = None;
                state.layer_drag = ScrollDrag {
                    active: true,
                    y: mouse.1 as f64,
                };
                return Action::None;
            }
            if let Some(index) = layer_at(ui, state, mouse) {
                state.selected_layer = Some(index);
                *focus = None;
            }
        }
        CustomizeKind::SingleBiome => {
            // A press on the 6 px track starts a thumb drag; the list takes the
            // focus so its selection border turns white, like the Language
            // list's.
            if biome_scrollbar_at(assets, ui, state, mouse) {
                *focus = None;
                state.biome_drag = ScrollDrag {
                    active: true,
                    y: mouse.1 as f64,
                };
                return Action::None;
            }
            if let Some(biome) = biome_at(assets, ui, state, mouse) {
                state.biome = biome;
                *focus = None;
            } else if *focus == Some(CUSTOMIZE_BIOME_SEARCH_ID) {
                *focus = None;
            }
        }
    }
    Action::None
}

pub fn scroll_customize(
    assets: &Assets,
    ui: Ui,
    kind: CustomizeKind,
    state: &mut CustomizeState,
    direction: f32,
) -> bool {
    match kind {
        CustomizeKind::Flat => {
            let max = max_layer_scroll(ui, state);
            scroll_by(&mut state.layer_scroll, direction, max);
        }
        CustomizeKind::SingleBiome => {
            let max = max_biome_scroll(ui, assets, state);
            scroll_by(&mut state.biome_scroll, direction, max);
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Superflat presets (`PresetFlatWorldScreen`)
// ---------------------------------------------------------------------------

pub const PRESETS_USE_ID: u32 = 605;
pub const PRESETS_CANCEL_ID: u32 = 606;

/// `PresetFlatWorldScreen`: title at 8, the share label at `(51, 30)`, a
/// `width - 100` wide export box at `(50, 40)`, the list label at `(51, 68)`,
/// the preset list from 80 to `height - 37` and the 150 px pair at
/// `height - 28`. The list is a `PresetsList` (24 px, 220 px rows).
const PRESETS_TITLE_Y: i32 = 8;
const PRESETS_EXPORT: Rect = Rect::new(50, 40, 0, 20);
const PRESETS_LIST_TOP: i32 = 80;
const PRESETS_LIST_BOTTOM_GAP: i32 = 37;
const PRESETS_ROW: i32 = 24;
/// `ChatFormatting.GRAY` (`-6250336`).
const PRESETS_GREY: u32 = 0xFFA0_A0A0;

pub struct FlatPreset {
    /// `flat_world_preset.minecraft.*` name key.
    pub key: &'static str,
    /// The preset file's `display` item, drawn in the row's slot.
    pub display: &'static str,

    /// `biome.minecraft.*` the preset fixes the generator to.
    pub biome: &'static str,
    /// Bottom layer first, exactly like the datapack JSON the preset comes
    /// from. `CustomizeState.layers` stores the same list top-first.
    pub layers: &'static [(&'static str, i32)],
}

/// The entries of `minecraft:flat_level_generator_preset/visible`, in tag
/// order, transcribed from the 26.3 client's own preset files.
pub const FLAT_PRESETS: [FlatPreset; 9] = [
    FlatPreset {
        key: "flat_world_preset.minecraft.classic_flat",
        display: "item.minecraft.grass_block",
        biome: "biome.minecraft.plains",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.dirt", 2),
            ("block.minecraft.grass_block", 1),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.tunnelers_dream",
        display: "item.minecraft.stone",
        biome: "biome.minecraft.windswept_hills",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.stone", 230),
            ("block.minecraft.dirt", 5),
            ("block.minecraft.grass_block", 1),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.water_world",
        display: "item.minecraft.water_bucket",
        biome: "biome.minecraft.deep_ocean",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.deepslate", 64),
            ("block.minecraft.stone", 5),
            ("block.minecraft.dirt", 5),
            ("block.minecraft.gravel", 5),
            ("block.minecraft.water", 90),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.overworld",
        display: "item.minecraft.short_grass",
        biome: "biome.minecraft.plains",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.stone", 59),
            ("block.minecraft.dirt", 3),
            ("block.minecraft.grass_block", 1),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.snowy_kingdom",
        display: "item.minecraft.snow",
        biome: "biome.minecraft.snowy_plains",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.stone", 59),
            ("block.minecraft.dirt", 3),
            ("block.minecraft.grass_block", 1),
            ("block.minecraft.snow", 1),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.bottomless_pit",
        display: "item.minecraft.feather",
        biome: "biome.minecraft.plains",
        layers: &[
            ("block.minecraft.cobblestone", 2),
            ("block.minecraft.dirt", 3),
            ("block.minecraft.grass_block", 1),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.desert",
        display: "item.minecraft.sand",
        biome: "biome.minecraft.desert",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.stone", 3),
            ("block.minecraft.sandstone", 52),
            ("block.minecraft.sand", 8),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.redstone_ready",
        display: "item.minecraft.redstone",
        biome: "biome.minecraft.desert",
        layers: &[
            ("block.minecraft.bedrock", 1),
            ("block.minecraft.stone", 3),
            ("block.minecraft.sandstone", 116),
        ],
    },
    FlatPreset {
        key: "flat_world_preset.minecraft.the_void",
        display: "item.minecraft.barrier",
        biome: "biome.minecraft.the_void",
        layers: &[("block.minecraft.air", 1)],
    },
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetsState {
    pub selected: Option<usize>,
    pub scroll: i32,
    pub drag: ScrollDrag,
    /// `AbstractSelectionList.isFocused`: the selected row's border is white
    /// while the list owns the focus, grey once the export box is clicked.
    pub list_focused: bool,
    /// The text in the export box: the selected preset in the game's flat-world
    /// string format (`height*block,...;biome`, e.g. `2*minecraft:dirt`).
    pub export: String,
}

pub fn presets_list_rect(ui: Ui) -> Rect {
    Rect::new(
        0,
        PRESETS_LIST_TOP,
        ui.width,
        (ui.height - PRESETS_LIST_BOTTOM_GAP - PRESETS_LIST_TOP).max(0),
    )
}

fn preset_row_top(ui: Ui, index: usize, scroll: i32) -> i32 {
    presets_list_rect(ui).y + FIRST_ENTRY + index as i32 * PRESETS_ROW - scroll
}

fn max_presets_scroll(ui: Ui) -> i32 {
    let content = FIRST_ENTRY + FLAT_PRESETS.len() as i32 * PRESETS_ROW;
    (content - presets_list_rect(ui).h).max(0)
}

fn preset_at(ui: Ui, state: &PresetsState, mouse: (i32, i32)) -> Option<usize> {
    let list = presets_list_rect(ui);
    let row_x = customize_row_x(ui);
    if !list.contains(mouse.0, mouse.1)
        || mouse.0 < row_x
        || mouse.0 >= row_x + CUSTOMIZE_ROW_WIDTH
    {
        return None;
    }
    (0..FLAT_PRESETS.len()).find(|index| {
        let top = preset_row_top(ui, *index, state.scroll);
        mouse.1 >= top && mouse.1 < top + PRESETS_ROW
    })
}

/// `PresetFlatWorldScreen.save`: the layers bottom-first, `*height` only when
/// the height is above one, then `;biome`.
fn flat_string<'a>(layers: impl Iterator<Item = (&'a str, i32)>, biome: &str) -> String {
    let layers = layers
        .map(|(block, height)| {
            let id = block.trim_start_matches("block.minecraft.");
            // `FlatLayerInfo.toString`: the count comes first, so the default
            // preset reads `2*minecraft:dirt`.
            if height > 1 {
                format!("{height}*minecraft:{id}")
            } else {
                format!("minecraft:{id}")
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let biome = biome.trim_start_matches("biome.minecraft.");
    format!("{layers};minecraft:{biome}")
}

fn preset_export(preset: &FlatPreset) -> String {
    flat_string(preset.layers.iter().copied(), preset.biome)
}

/// The export box's initial value: the editor's current settings, which is
/// what `PresetFlatWorldScreen.init` puts there.
pub fn customize_export(state: &CustomizeState) -> String {
    flat_string(
        state.layers.iter().rev().map(|layer| (layer.block, layer.height)),
        BIOMES[state.biome],
    )
}

pub fn apply_preset(state: &mut CustomizeState, index: usize) {
    let Some(preset) = FLAT_PRESETS.get(index) else {
        return;
    };
    state.layers = preset
        .layers
        .iter()
        .rev()
        .map(|(block, height)| FlatLayer {
            block,
            height: *height,
        })
        .collect();
    if let Some(biome) = BIOMES.iter().position(|key| *key == preset.biome) {
        state.biome = biome;
    }
    state.selected_layer = None;
    state.layer_scroll = 0;
}

pub fn presets_widgets(assets: &Assets, ui: Ui, state: &PresetsState) -> Widgets {
    let center = ui.width / 2;
    let mut widgets = Widgets::new();
    // `updateButtonValidity`: Use Preset needs a selected row, or more than
    // one character in the export box.
    let use_preset = Rect::new(center - 155, ui.height - 28, SUB_BUTTON_WIDTH, BUTTON_HEIGHT);
    if state.selected.is_some() || state.export.chars().count() > 1 {
        widgets.button(
            use_preset,
            assets.text("createWorld.customize.presets.select"),
            PRESETS_USE_ID,
        );
    } else {
        widgets.disabled_button(
            use_preset,
            assets.text("createWorld.customize.presets.select"),
            PRESETS_USE_ID,
        );
    }
    widgets.button(
        Rect::new(center + 5, ui.height - 28, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        PRESETS_CANCEL_ID,
    );
    widgets
}

fn draw_preset_list(painter: &mut Painter, assets: &Assets, ui: Ui, state: &PresetsState) {
    let list = presets_list_rect(ui);
    let row_x = customize_row_x(ui);
    let content_x = row_x + CONTENT_PAD;
    painter.push_clip(list);
    for (index, preset) in FLAT_PRESETS.iter().enumerate() {
        let top = preset_row_top(ui, index, state.scroll);
        if top + PRESETS_ROW < list.y || top > list.y + list.h {
            continue;
        }
        // `extractSelection`: a one-pixel border in the selection colour around
        // black. `ObjectSelectionList.extractItem` passes white while the list
        // is focused and 0xFF808080 otherwise; there is no row hover wash.
        if state.selected == Some(index) {
            let border = if state.list_focused {
                0xFFFF_FFFF
            } else {
                0xFF80_8080
            };
            painter.fill(
                &assets.white,
                Rect::new(row_x, top, CUSTOMIZE_ROW_WIDTH, PRESETS_ROW),
                border,
            );
            painter.fill(
                &assets.white,
                Rect::new(row_x + 1, top + 1, CUSTOMIZE_ROW_WIDTH - 2, PRESETS_ROW - 2),
                0xFF00_0000,
            );
        }
        // `blitSlot(getContentX(), getContentY())`, then the name 18 + 5 px to
        // the slot's right and 6 px down the 24 px row.
        draw_item_slot(
            painter,
            assets,
            Rect::new(content_x, top + CONTENT_PAD, 18, 18),
            preset.display,
        );
        assets.font.draw(
            painter,
            &assets.text(preset.key),
            content_x + 23,
            top + CONTENT_PAD + 6,
            WHITE,
            true,
        );
    }
    painter.pop_clip();
    let max = max_presets_scroll(ui);
    draw_scrollbar(
        painter,
        assets,
        list,
        row_x + CUSTOMIZE_ROW_WIDTH,
        state.scroll,
        max + list.h,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_presets(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &PresetsState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("createWorld.customize.presets.title"),
        ui.width / 2,
        PRESETS_TITLE_Y,
        WHITE,
        true,
    );
    assets.font.draw(
        &mut painter,
        &assets.text("createWorld.customize.presets.share"),
        51,
        30,
        PRESETS_GREY,
        true,
    );
    draw_text_field(
        &mut painter,
        assets,
        Rect::new(
            PRESETS_EXPORT.x,
            PRESETS_EXPORT.y,
            (ui.width - 100).max(20),
            PRESETS_EXPORT.h,
        ),
        &state.export,
        None,
        HINT,
        false,
        false,
        state.export.chars().count(),
    );
    assets.font.draw(
        &mut painter,
        &assets.text("createWorld.customize.presets.list"),
        51,
        68,
        PRESETS_GREY,
        true,
    );
    // `ObjectSelectionList` draws its section wash and the two section lines
    // just outside the list's bounds, like every other list page.
    let list = presets_list_rect(ui);
    menu::draw_list_chrome(&mut painter, assets, ui, list.y, list.y + list.h);
    draw_preset_list(&mut painter, assets, ui, state);
    presets_widgets(assets, ui, state).render(&mut painter, assets, mouse, focused);
}

pub fn click_presets(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut PresetsState,
    customize: &mut CustomizeState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = presets_widgets(assets, ui, state).hit(mouse) {
        *focus = Some(id);
        return match id {
            PRESETS_USE_ID => {
                if let Some(index) = state.selected {
                    apply_preset(customize, index);
                }
                Action::Pop
            }
            PRESETS_CANCEL_ID => Action::Pop,
            _ => Action::None,
        };
    }
    if presets_scrollbar_at(ui, mouse) {
        *focus = None;
        state.drag = ScrollDrag {
            active: true,
            y: mouse.1 as f64,
        };
        return Action::None;
    }
    if let Some(index) = preset_at(ui, state, mouse) {
        state.selected = Some(index);
        state.export = preset_export(&FLAT_PRESETS[index]);
        state.list_focused = true;
        *focus = None;
    } else {
        // The export box is a text field too: pressing it takes the selection
        // highlight away from the list, which leaves its border grey.
        let export = Rect::new(
            PRESETS_EXPORT.x,
            PRESETS_EXPORT.y,
            (ui.width - 100).max(20),
            PRESETS_EXPORT.h,
        );
        if export.contains(mouse.0, mouse.1) {
            state.list_focused = false;
        }
        *focus = None;
    }
    Action::None
}

pub fn presets_scrollbar_at(ui: Ui, mouse: (i32, i32)) -> bool {
    scrollbar_at(
        presets_list_rect(ui),
        customize_row_x(ui) + CUSTOMIZE_ROW_WIDTH,
        FIRST_ENTRY + FLAT_PRESETS.len() as i32 * PRESETS_ROW,
        mouse,
    )
}

pub fn drag_presets(ui: Ui, state: &mut PresetsState, mouse_y: f64) {
    drag_scroll(
        &mut state.scroll,
        &mut state.drag,
        presets_list_rect(ui),
        FIRST_ENTRY + FLAT_PRESETS.len() as i32 * PRESETS_ROW,
        mouse_y,
    );
}

pub fn scroll_presets(ui: Ui, state: &mut PresetsState, direction: f32) -> bool {
    let max = max_presets_scroll(ui);
    scroll_by(&mut state.scroll, direction, max);
    true
}

// ---------------------------------------------------------------------------
// Game Rules (`WorldCreationGameRulesScreen`)
// ---------------------------------------------------------------------------

const RULES_HEADER: i32 = 36;
const RULES_FOOTER: i32 = 33;
const RULE_ROW: i32 = 24;
/// `AbstractSelectionList.getRowWidth`'s default: `ContainerObjectSelectionList`
/// does not override it, so the rule rows are 220 px centred, not full width.
const RULES_ROW_WIDTH: i32 = 220;

fn rule_row_x(ui: Ui) -> i32 {
    ui.width / 2 - RULES_ROW_WIDTH / 2
}

/// `gamerule.category.*`, in `GameRuleCategory.SORT_ORDER` order.
pub const GAME_RULE_CATEGORIES: [&str; 7] = [
    "gamerule.category.player",
    "gamerule.category.mobs",
    "gamerule.category.spawning",
    "gamerule.category.drops",
    "gamerule.category.updates",
    "gamerule.category.chat",
    "gamerule.category.misc",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameRuleKind {
    Bool(bool),
    /// `GameRules.registerInteger`: the default plus the range an entry
    /// accepts. The two-argument helper leaves the ceiling unbounded.
    Int { default: i32, min: i32, max: i32 },
}

#[derive(Clone, Copy, Debug)]
pub struct GameRuleDef {
    /// 26.3's registry id. `RuleList` sorts a category's rules by it.
    pub id: &'static str,
    /// Index into [`GAME_RULE_CATEGORIES`].
    pub category: usize,
    /// `gamerule.*` label key. 26.3 derives `gamerule.minecraft.<id>` from the
    /// registry, and the shipped English names for the rules that predate the
    /// rename still live under their original keys, which is what the game
    /// prints.
    pub key: &'static str,
    pub kind: GameRuleKind,
}

const fn boolean(id: &'static str, category: usize, key: &'static str, default: bool) -> GameRuleDef {
    GameRuleDef {
        id,
        category,
        key,
        kind: GameRuleKind::Bool(default),
    }
}

const fn integer(
    id: &'static str,
    category: usize,
    key: &'static str,
    default: i32,
    min: i32,
) -> GameRuleDef {
    GameRuleDef {
        id,
        category,
        key,
        kind: GameRuleKind::Int {
            default,
            min,
            max: i32::MAX,
        },
    }
}

const fn ranged(
    id: &'static str,
    category: usize,
    key: &'static str,
    default: i32,
    min: i32,
    max: i32,
) -> GameRuleDef {
    GameRuleDef {
        id,
        category,
        key,
        kind: GameRuleKind::Int { default, min, max },
    }
}

/// Every rule `GameRules`' static block registers in 26.3, in the order
/// `RuleList.populateChildren` shows them: categories in `SORT_ORDER`, each
/// category's rules sorted by registry id.
pub const GAME_RULES: [GameRuleDef; 59] = [
    boolean("drowning_damage", 0, "gamerule.drowningDamage", true),
    boolean(
        "elytra_movement_check",
        0,
        "gamerule.minecraft.elytra_movement_check",
        true,
    ),
    boolean(
        "ender_pearls_vanish_on_death",
        0,
        "gamerule.enderPearlsVanishOnDeath",
        true,
    ),
    boolean("fall_damage", 0, "gamerule.fallDamage", true),
    boolean("fire_damage", 0, "gamerule.fireDamage", true),
    boolean("freeze_damage", 0, "gamerule.freezeDamage", true),
    boolean("immediate_respawn", 0, "gamerule.doImmediateRespawn", false),
    boolean("keep_inventory", 0, "gamerule.keepInventory", false),
    boolean("limited_crafting", 0, "gamerule.doLimitedCrafting", false),
    boolean("locator_bar", 0, "gamerule.locatorBar", true),
    boolean(
        "natural_health_regeneration",
        0,
        "gamerule.naturalRegeneration",
        true,
    ),
    boolean(
        "player_movement_check",
        0,
        "gamerule.minecraft.player_movement_check",
        true,
    ),
    integer(
        "players_nether_portal_creative_delay",
        0,
        "gamerule.playersNetherPortalCreativeDelay",
        0,
        0,
    ),
    integer(
        "players_nether_portal_default_delay",
        0,
        "gamerule.playersNetherPortalDefaultDelay",
        80,
        0,
    ),
    integer(
        "players_sleeping_percentage",
        0,
        "gamerule.playersSleepingPercentage",
        100,
        0,
    ),
    boolean("pvp", 0, "gamerule.pvp", true),
    integer("respawn_radius", 0, "gamerule.spawnRadius", 10, 0),
    boolean(
        "spectators_generate_chunks",
        0,
        "gamerule.spectatorsGenerateChunks",
        true,
    ),
    boolean(
        "forgive_dead_players",
        1,
        "gamerule.forgiveDeadPlayers",
        true,
    ),
    integer("max_entity_cramming", 1, "gamerule.maxEntityCramming", 24, 0),
    boolean("mob_griefing", 1, "gamerule.mobGriefing", true),
    boolean("raids", 1, "gamerule.minecraft.raids", true),
    boolean("universal_anger", 1, "gamerule.universalAnger", false),
    boolean("spawn_mobs", 2, "gamerule.doMobSpawning", true),
    boolean("spawn_monsters", 2, "gamerule.spawnMonsters", true),
    boolean("spawn_patrols", 2, "gamerule.doPatrolSpawning", true),
    boolean("spawn_phantoms", 2, "gamerule.doInsomnia", true),
    boolean(
        "spawn_wandering_traders",
        2,
        "gamerule.doTraderSpawning",
        true,
    ),
    boolean("spawn_wardens", 2, "gamerule.doWardenSpawning", true),
    boolean("block_drops", 3, "gamerule.doTileDrops", true),
    boolean(
        "block_explosion_drop_decay",
        3,
        "gamerule.blockExplosionDropDecay",
        true,
    ),
    boolean("entity_drops", 3, "gamerule.doEntityDrops", true),
    boolean("mob_drops", 3, "gamerule.doMobLoot", true),
    boolean(
        "mob_explosion_drop_decay",
        3,
        "gamerule.mobExplosionDropDecay",
        true,
    ),
    boolean(
        "projectiles_can_break_blocks",
        3,
        "gamerule.projectilesCanBreakBlocks",
        true,
    ),
    boolean(
        "tnt_explosion_drop_decay",
        3,
        "gamerule.tntExplosionDropDecay",
        false,
    ),
    boolean("advance_time", 4, "gamerule.doDaylightCycle", true),
    boolean("advance_weather", 4, "gamerule.doWeatherCycle", true),
    integer(
        "fire_spread_radius_around_player",
        4,
        "gamerule.minecraft.fire_spread_radius_around_player",
        128,
        1,
    ),
    boolean(
        "lava_source_conversion",
        4,
        "gamerule.lavaSourceConversion",
        false,
    ),
    ranged(
        "max_snow_accumulation_height",
        4,
        "gamerule.snowAccumulationHeight",
        1,
        0,
        8,
    ),
    integer("random_tick_speed", 4, "gamerule.randomTickSpeed", 3, 0),
    boolean("spread_vines", 4, "gamerule.doVinesSpread", true),
    boolean(
        "water_source_conversion",
        4,
        "gamerule.waterSourceConversion",
        true,
    ),
    boolean(
        "command_block_output",
        5,
        "gamerule.commandBlockOutput",
        true,
    ),
    boolean("log_admin_commands", 5, "gamerule.logAdminCommands", true),
    boolean(
        "send_command_feedback",
        5,
        "gamerule.sendCommandFeedback",
        true,
    ),
    boolean(
        "show_advancement_messages",
        5,
        "gamerule.announceAdvancements",
        true,
    ),
    boolean("show_death_messages", 5, "gamerule.showDeathMessages", true),
    boolean(
        "allow_entering_nether_using_portals",
        6,
        "gamerule.allowEnteringNetherUsingPortals",
        true,
    ),
    boolean(
        "command_blocks_work",
        6,
        "gamerule.commandBlocksEnabled",
        true,
    ),
    boolean("global_sound_events", 6, "gamerule.globalSoundEvents", true),
    integer(
        "max_block_modifications",
        6,
        "gamerule.commandModificationBlockLimit",
        32768,
        1,
    ),
    integer("max_command_forks", 6, "gamerule.maxCommandForkCount", 65536, 0),
    integer(
        "max_command_sequence_length",
        6,
        "gamerule.maxCommandChainLength",
        65536,
        0,
    ),
    ranged(
        "max_minecart_speed",
        6,
        "gamerule.minecartMaxSpeed",
        8,
        1,
        1000,
    ),
    boolean("reduced_debug_info", 6, "gamerule.reducedDebugInfo", false),
    boolean("spawner_blocks_work", 6, "gamerule.spawnerBlocksEnabled", true),
    boolean("tnt_explodes", 6, "gamerule.tntExplodes", true),
];

/// One row's value. Integer rules keep the `EditBox` text exactly as typed, so
/// an out-of-range entry stays visible (and red) until it is fixed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameRuleValue {
    Bool(bool),
    Int(String),
}

impl GameRuleValue {
    fn of(rule: &GameRuleDef) -> Self {
        match rule.kind {
            GameRuleKind::Bool(default) => Self::Bool(default),
            GameRuleKind::Int { default, .. } => Self::Int(default.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameRulesState {
    /// One value per [`GAME_RULES`] entry, in that order.
    pub values: Vec<GameRuleValue>,
    pub search: String,
    pub scroll: i32,
    pub drag: ScrollDrag,
    /// The integer rule whose `EditBox` owns the keyboard.
    pub editing: Option<usize>,
}

impl Default for GameRulesState {
    fn default() -> Self {
        Self {
            values: GAME_RULES.iter().map(GameRuleValue::of).collect(),
            search: String::new(),
            scroll: 0,
            drag: ScrollDrag::default(),
            editing: None,
        }
    }
}

fn game_rule_description_key(rule: &GameRuleDef) -> String {
    format!("{}.description", rule.key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameRuleRow {
    Category(usize),
    Rule(usize),
}

/// `RuleList.populateChildren`: categories in label order, their rules sorted
/// by registry id, both filtered by `gui.game_rule.search` matching the
/// category, the rule label or its description.
fn visible_game_rule_rows(assets: &Assets, state: &GameRulesState) -> Vec<GameRuleRow> {
    let query = state.search.trim().to_lowercase();
    let mut rows = Vec::new();
    for (category, category_key) in GAME_RULE_CATEGORIES.iter().enumerate() {
        let category_label = assets.text(category_key).to_lowercase();
        let category_matches = !query.is_empty() && category_label.contains(&query);
        let mut rules: Vec<usize> = GAME_RULES
            .iter()
            .enumerate()
            .filter(|(_, rule)| rule.category == category)
            .filter(|(_, rule)| {
                if query.is_empty() || category_matches {
                    return true;
                }
                if assets.text(rule.key).to_lowercase().contains(&query) {
                    return true;
                }
                assets
                    .tooltip(&game_rule_description_key(rule))
                    .is_some_and(|text| text.to_lowercase().contains(&query))
            })
            .map(|(index, _)| index)
            .collect();
        rules.sort_by_key(|index| GAME_RULES[*index].id);
        if rules.is_empty() {
            continue;
        }
        rows.push(GameRuleRow::Category(category));
        rows.extend(rules.into_iter().map(GameRuleRow::Rule));
    }
    rows
}

pub fn game_rules_list_rect(ui: Ui) -> Rect {
    Rect::new(
        0,
        RULES_HEADER,
        ui.width,
        (ui.height - RULES_FOOTER - RULES_HEADER).max(0),
    )
}

fn rule_row_top(ui: Ui, index: usize, scroll: i32) -> i32 {
    game_rules_list_rect(ui).y + FIRST_ENTRY + index as i32 * RULE_ROW - scroll
}

fn max_game_rules_scroll(ui: Ui, assets: &Assets, state: &GameRulesState) -> i32 {
    let content = FIRST_ENTRY + visible_game_rule_rows(assets, state).len() as i32 * RULE_ROW;
    (content - game_rules_list_rect(ui).h).max(0)
}

fn game_rules_content(assets: &Assets, state: &GameRulesState) -> i32 {
    FIRST_ENTRY + visible_game_rule_rows(assets, state).len() as i32 * RULE_ROW
}

/// `GameRuleEntry.extractContent`: the 44 px cycle or edit box is right-aligned
/// 45 px inside the row's content edge, 2 px down the 24 px row.
fn rule_switch_rect(ui: Ui, row_y: i32) -> Rect {
    Rect::new(
        rule_row_x(ui) + RULES_ROW_WIDTH - CONTENT_PAD - 45,
        row_y + CONTENT_PAD,
        44,
        BUTTON_HEIGHT,
    )
}

fn rule_at(assets: &Assets, ui: Ui, state: &GameRulesState, mouse: (i32, i32)) -> Option<usize> {
    let list = game_rules_list_rect(ui);
    if !list.contains(mouse.0, mouse.1) {
        return None;
    }
    for (row, entry) in visible_game_rule_rows(assets, state).into_iter().enumerate() {
        let GameRuleRow::Rule(rule) = entry else {
            continue;
        };
        let top = rule_row_top(ui, row, state.scroll);
        if rule_switch_rect(ui, top).contains(mouse.0, mouse.1) {
            return Some(rule);
        }
    }
    None
}

pub fn game_rules_scrollbar_at(
    assets: &Assets,
    ui: Ui,
    state: &GameRulesState,
    mouse: (i32, i32),
) -> bool {
    scrollbar_at(
        game_rules_list_rect(ui),
        rule_row_x(ui) + RULES_ROW_WIDTH,
        game_rules_content(assets, state),
        mouse,
    )
}

/// The track beside the rule rows, which `AbstractScrollArea` hands to a drag
/// on the press itself.
pub fn drag_game_rules(
    assets: &Assets,
    ui: Ui,
    state: &mut GameRulesState,
    mouse_y: f64,
) {
    let content = game_rules_content(assets, state);
    drag_scroll(
        &mut state.scroll,
        &mut state.drag,
        game_rules_list_rect(ui),
        content,
        mouse_y,
    );
}

/// `IntegerRuleEntry`'s responder: digits only, and the value is kept while it
/// is out of range so the player can finish typing.
pub fn type_game_rule(state: &mut GameRulesState, input: Option<&str>, backspace: bool) {
    let Some(index) = state.editing else {
        return;
    };
    let GameRuleValue::Int(value) = &mut state.values[index] else {
        return;
    };
    if backspace {
        value.pop();
        return;
    }
    if let Some(text) = input {
        for ch in text.chars().filter(char::is_ascii_digit) {
            if value.chars().count() < 10 {
                value.push(ch);
            }
        }
    }
}

/// `GameRule.deserialize` for the integer rules: a plain base-ten number that
/// the rule's range accepts.
fn rule_int_in_range(rule: &GameRuleDef, text: &str) -> Option<i32> {
    let GameRuleKind::Int { min, max, .. } = rule.kind else {
        return None;
    };
    text.trim()
        .parse::<i32>()
        .ok()
        .filter(|value| *value >= min && *value <= max)
}

pub fn game_rules_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let (left, right) = sub_buttons(ui);
    let y = sub_footer_y(ui);
    let mut widgets = Widgets::new();
    widgets.text_field(
        Rect::new(ui.width / 2 - 100, 17, 200, 15),
        GAME_RULES_SEARCH_ID,
    );
    widgets.button(
        Rect::new(left, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.done"),
        GAME_RULES_DONE_ID,
    );
    widgets.button(
        Rect::new(right, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        GAME_RULES_CANCEL_ID,
    );
    widgets
}

fn draw_game_rules_list(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    state: &GameRulesState,
    mouse: (i32, i32),
) {
    let list = game_rules_list_rect(ui);
    painter.push_clip(list);
    let row_x = rule_row_x(ui);
    let content_x = row_x + CONTENT_PAD;
    for (row, entry) in visible_game_rule_rows(assets, state).into_iter().enumerate() {
        let top = rule_row_top(ui, row, state.scroll);
        if top + RULE_ROW < list.y || top > list.y + list.h {
            continue;
        }
        match entry {
            GameRuleRow::Category(category) => {
                let label = assets.text(GAME_RULE_CATEGORIES[category]);
                let width = assets.font.width_bold(&label);
                // `CategoryRuleEntry` centres its `FocusableTextWidget` on the
                // row, and the label is bold yellow and underlined.
                draw_underlined(
                    painter,
                    assets,
                    &label,
                    row_x + RULES_ROW_WIDTH / 2 - width / 2,
                    top + CONTENT_PAD + 6,
                    0xFFFF_FF55,
                );
            }
            GameRuleRow::Rule(rule) => {
                let def = &GAME_RULES[rule];
                let label = assets.text(def.key);
                let lines = assets.font.wrap(&label, 170);
                let text_y = if lines.len() > 1 {
                    top + CONTENT_PAD
                } else {
                    top + CONTENT_PAD + 5
                };
                for (line, text) in lines.iter().enumerate() {
                    assets.font.draw(
                        painter,
                        text,
                        content_x,
                        text_y + line as i32 * 10,
                        WHITE,
                        true,
                    );
                }
                let field = rule_switch_rect(ui, top);
                match &state.values[rule] {
                    GameRuleValue::Bool(on) => {
                        let hovered = field.contains(mouse.0, mouse.1);
                        widget::button(
                            painter,
                            assets,
                            field,
                            &assets.text(if *on { "options.on" } else { "options.off" }),
                            if hovered {
                                ButtonState::Hovered
                            } else {
                                ButtonState::Normal
                            },
                        );
                    }
                    GameRuleValue::Int(value) => {
                        let color = if rule_int_in_range(def, value).is_some() {
                            0xFFE0_E0E0
                        } else {
                            // `IntegerRuleEntry` paints unparsable values red.
                            0xFFFF_0000
                        };
                        draw_text_field_colored(
                            painter,
                            assets,
                            field,
                            value,
                            None,
                            HINT,
                            false,
                            state.editing == Some(rule),
                            value.chars().count(),
                            color,
                        );
                    }
                }
            }
        }
    }
    painter.pop_clip();
    let content = game_rules_content(assets, state);
    draw_scrollbar(
        painter,
        assets,
        list,
        row_x + RULES_ROW_WIDTH,
        state.scroll,
        content,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_game_rules(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &GameRulesState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("editGamerule.title"),
        ui.width / 2,
        4,
        WHITE,
        true,
    );
    let hint = assets.text("gui.game_rule.search");
    draw_text_field(
        &mut painter,
        assets,
        Rect::new(ui.width / 2 - 100, 17, 200, 15),
        &state.search,
        Some(&hint),
        menu::SEARCH_HINT,
        true,
        focused == Some(GAME_RULES_SEARCH_ID),
        state.search.chars().count(),
    );
    let list = game_rules_list_rect(ui);
    menu::draw_list_chrome(&mut painter, assets, ui, list.y, list.y + list.h);
    draw_game_rules_list(&mut painter, assets, ui, state, mouse);
    game_rules_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

pub fn click_game_rules(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut GameRulesState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = game_rules_widgets(assets, ui).hit(mouse) {
        *focus = Some(id);
        state.editing = None;
        return match id {
            GAME_RULES_DONE_ID | GAME_RULES_CANCEL_ID => Action::Pop,
            _ => Action::None,
        };
    }
    if game_rules_scrollbar_at(assets, ui, state, mouse) {
        *focus = None;
        state.editing = None;
        state.drag = ScrollDrag {
            active: true,
            y: mouse.1 as f64,
        };
        return Action::None;
    }
    if let Some(rule) = rule_at(assets, ui, state, mouse) {
        *focus = None;
        match &mut state.values[rule] {
            GameRuleValue::Bool(on) => {
                *on = !*on;
                state.editing = None;
            }
            GameRuleValue::Int(_) => state.editing = Some(rule),
        }
    } else {
        state.editing = None;
        if *focus == Some(GAME_RULES_SEARCH_ID) {
            *focus = None;
        }
    }
    Action::None
}

pub fn scroll_game_rules(
    assets: &Assets,
    ui: Ui,
    state: &mut GameRulesState,
    direction: f32,
) -> bool {
    let max = max_game_rules_scroll(ui, assets, state);
    scroll_by(&mut state.scroll, direction, max);
    true
}

// ---------------------------------------------------------------------------
// Experiments (`ExperimentsScreen`)
// ---------------------------------------------------------------------------

/// `HeaderAndFooterLayout(screen)`: a 33 px header and footer.
const EXPERIMENTS_HEADER: i32 = 33;
const EXPERIMENTS_FOOTER: i32 = 33;
/// `MultiLineTextWidget.setMaxWidth(310)` on the red warning.
const EXPERIMENTS_COLUMN: i32 = 310;
/// `ScrollableLayout`'s 4 px scrollbar spacing plus the 6 px bar, reserved on
/// both sides (`ReserveStrategy.BOTH`), so the container is 20 px wider than
/// its content.
const EXPERIMENTS_SCROLLBAR_RESERVE: i32 = 10;
const EXPERIMENTS_CONTAINER: i32 = EXPERIMENTS_COLUMN + 2 * EXPERIMENTS_SCROLLBAR_RESERVE;
/// `SwitchGrid.builder(299)`: the grid inside the 310 px column.
const EXPERIMENTS_GRID_WIDTH: i32 = 299;
const EXPERIMENTS_SWITCH_WIDTH: i32 = 44;
const EXPERIMENTS_SWITCH_ROW: i32 = 20;
/// `setMaxWidth(width - paddingLeft - buttonWidth)` on each info widget.
const EXPERIMENTS_INFO_WIDTH: i32 = EXPERIMENTS_GRID_WIDTH - EXPERIMENTS_SWITCH_WIDTH;
/// `withInfoUnderneath(2, true)` reserves two 9 px text rows per entry, and
/// the info cell's `paddingTop(-rowSpacing)` pulls it up under the switch.
const EXPERIMENT_INFO_ROWS: i32 = 2;
const EXPERIMENT_ROW_SPACING: i32 = 4;
/// The grid's own `GridLayout.rowSpacing(4)`: the first switch row starts one
/// spacing into the grid, and every switch/info pair repeats every 42 px.
const EXPERIMENT_FIRST_ROW: i32 = EXPERIMENT_ROW_SPACING;
const EXPERIMENT_ROW_PITCH: i32 = EXPERIMENT_INFO_ROWS * 9 + 20 + EXPERIMENT_ROW_SPACING;
/// The warning's `paddingBottom(15)` in `LinearLayout`.
const EXPERIMENTS_INFO_PADDING: i32 = 15;
/// `ScrollableLayout`'s 130 px scroll-area floor.
const EXPERIMENTS_SCROLL_HEIGHT: i32 = 130;

#[derive(Clone, Copy, Debug)]
pub struct ExperimentDef {
    pub name: &'static str,
    pub description: &'static str,
}

/// The feature packs `ExperimentsScreen` lists (`PackSource.FEATURE`). The 26.3
/// client ships exactly these three under `data/minecraft/datapacks/`; the
/// other `dataPack.*` names belong to datapacks of other versions.
pub const EXPERIMENTS: [ExperimentDef; 3] = [
    ExperimentDef {
        name: "dataPack.minecart_improvements.name",
        description: "dataPack.minecart_improvements.description",
    },
    ExperimentDef {
        name: "dataPack.redstone_experiments.name",
        description: "dataPack.redstone_experiments.description",
    },
    ExperimentDef {
        name: "dataPack.trade_rebalance.name",
        description: "dataPack.trade_rebalance.description",
    },
];

#[derive(Clone, Debug, PartialEq)]
pub struct ExperimentsState {
    pub values: Vec<bool>,
    pub scroll: i32,
    pub drag: ScrollDrag,
}

impl Default for ExperimentsState {
    fn default() -> Self {
        Self {
            values: vec![false; EXPERIMENTS.len()],
            scroll: 0,
            drag: ScrollDrag::default(),
        }
    }
}

fn experiments_info(assets: &Assets) -> Vec<String> {
    assets.font.wrap(
        &assets.text("selectWorld.experiments.info"),
        EXPERIMENTS_COLUMN,
    )
}

/// The warning block's width: `MultiLineLabel.getWidth`, the widest line.
fn experiments_info_width(assets: &Assets) -> i32 {
    experiments_info(assets)
        .iter()
        .map(|line| assets.font.width(line))
        .max()
        .unwrap_or(0)
}

/// `SwitchGrid.layout()`'s height: the spacer row, then one switch row and one
/// two-line info row per experiment.
fn experiments_grid_height() -> i32 {
    EXPERIMENT_ROW_PITCH * EXPERIMENTS.len() as i32
}

fn experiments_scroll_height() -> i32 {
    experiments_grid_height().min(EXPERIMENTS_SCROLL_HEIGHT)
}

fn experiments_contents_height(assets: &Assets) -> i32 {
    experiments_info(assets).len() as i32 * 9
        + EXPERIMENTS_INFO_PADDING
        + experiments_scroll_height()
}

/// `HeaderAndFooterLayout.arrangeElements`: the contents are centred between
/// the header and the footer, but the stack never starts more than 30 px below
/// the header.
fn experiments_contents_top(assets: &Assets, ui: Ui) -> i32 {
    (EXPERIMENTS_HEADER + 30)
        .min(ui.height - EXPERIMENTS_FOOTER - experiments_contents_height(assets))
        .max(0)
}

/// The `ScrollableLayout` container: it reserves a scrollbar on both sides of
/// the 310 px column and clips its children to itself.
fn experiments_view(assets: &Assets, ui: Ui) -> Rect {
    let top = experiments_contents_top(assets, ui)
        + experiments_info(assets).len() as i32 * 9
        + EXPERIMENTS_INFO_PADDING;
    Rect::new(
        ui.width / 2 - EXPERIMENTS_CONTAINER / 2,
        top,
        EXPERIMENTS_CONTAINER,
        experiments_scroll_height(),
    )
}

fn experiments_grid_left(assets: &Assets, ui: Ui) -> i32 {
    experiments_view(assets, ui).x + EXPERIMENTS_SCROLLBAR_RESERVE
}

fn experiment_row_top(assets: &Assets, ui: Ui, state: &ExperimentsState, index: usize) -> i32 {
    experiments_view(assets, ui).y
        + EXPERIMENT_FIRST_ROW
        + index as i32 * EXPERIMENT_ROW_PITCH
        - state.scroll
}

fn max_experiments_scroll() -> i32 {
    (experiments_grid_height() - experiments_scroll_height()).max(0)
}

/// The switch is right-aligned in the 299 px grid, not in the 310 px column.
fn experiment_switch_rect(
    assets: &Assets,
    ui: Ui,
    state: &ExperimentsState,
    index: usize,
) -> Rect {
    Rect::new(
        experiments_grid_left(assets, ui) + EXPERIMENTS_GRID_WIDTH - EXPERIMENTS_SWITCH_WIDTH,
        experiment_row_top(assets, ui, state, index),
        EXPERIMENTS_SWITCH_WIDTH,
        BUTTON_HEIGHT,
    )
}

fn experiment_at(
    assets: &Assets,
    ui: Ui,
    state: &ExperimentsState,
    mouse: (i32, i32),
) -> Option<usize> {
    if !experiments_view(assets, ui).contains(mouse.0, mouse.1) {
        return None;
    }
    (0..EXPERIMENTS.len())
        .find(|index| experiment_switch_rect(assets, ui, state, *index).contains(mouse.0, mouse.1))
}

pub fn experiments_scrollbar_at(
    assets: &Assets,
    ui: Ui,
    _state: &ExperimentsState,
    mouse: (i32, i32),
) -> bool {
    scrollbar_at(
        experiments_view(assets, ui),
        experiments_view(assets, ui).x + EXPERIMENTS_CONTAINER - 6 - 8,
        experiments_grid_height(),
        mouse,
    )
}

pub fn drag_experiments(assets: &Assets, ui: Ui, state: &mut ExperimentsState, mouse_y: f64) {
    drag_scroll(
        &mut state.scroll,
        &mut state.drag,
        experiments_view(assets, ui),
        experiments_grid_height(),
        mouse_y,
    );
}

pub fn experiments_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let (left, right) = sub_buttons(ui);
    let y = sub_footer_y(ui);
    let mut widgets = Widgets::new();
    widgets.button(
        Rect::new(left, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.done"),
        EXPERIMENTS_DONE_ID,
    );
    widgets.button(
        Rect::new(right, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        EXPERIMENTS_CANCEL_ID,
    );
    widgets
}

#[allow(clippy::too_many_arguments)]
pub fn render_experiments(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &ExperimentsState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("selectWorld.experiments"),
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    let info = experiments_info(assets);
    let top = experiments_contents_top(assets, ui);
    // The warning block is centred on the screen while its lines stay
    // left-aligned, and `ExperimentsScreen.INFO` is styled `ChatFormatting.RED`.
    let info_left = ui.width / 2 - experiments_info_width(assets) / 2;
    for (line, text) in info.iter().enumerate() {
        assets.font.draw(
            &mut painter,
            text,
            info_left,
            top + line as i32 * 9,
            0xFFFF_5555,
            true,
        );
    }
    let view = experiments_view(assets, ui);
    let grid_left = experiments_grid_left(assets, ui);
    painter.push_clip(view);
    for (index, experiment) in EXPERIMENTS.iter().enumerate() {
        let row_top = experiment_row_top(assets, ui, state, index);
        if row_top + EXPERIMENT_ROW_PITCH < view.y || row_top > view.y + view.h {
            continue;
        }
        // The label is a 9 px `StringWidget` centred in the 20 px switch row.
        assets.font.draw(
            &mut painter,
            &assets.text(experiment.name),
            grid_left,
            row_top + 5,
            WHITE,
            true,
        );
        let switch = experiment_switch_rect(assets, ui, state, index);
        widget::button(
            &mut painter,
            assets,
            switch,
            &assets.text(if state.values[index] {
                "options.on"
            } else {
                "options.off"
            }),
            if switch.contains(mouse.0, mouse.1) {
                ButtonState::Hovered
            } else {
                ButtonState::Normal
            },
        );
        // The info cell's `paddingTop(-rowSpacing)` puts the text one spacing
        // under the switch row, and its cell centres the block in the 255 px
        // column left of the switches.
        let description = assets.text(experiment.description);
        let lines: Vec<String> = assets
            .font
            .wrap(&description, EXPERIMENTS_INFO_WIDTH)
            .into_iter()
            .take(EXPERIMENT_INFO_ROWS as usize)
            .collect();
        let block = lines
            .iter()
            .map(|line| assets.font.width(line))
            .max()
            .unwrap_or(0);
        let text_left = grid_left + (EXPERIMENTS_INFO_WIDTH - block) / 2;
        for (line, text) in lines.iter().enumerate() {
            assets.font.draw(
                &mut painter,
                text,
                text_left,
                row_top + EXPERIMENTS_SWITCH_ROW + line as i32 * 9,
                0xFFAA_AAAA,
                true,
            );
        }
    }
    painter.pop_clip();
    draw_scrollbar(
        &mut painter,
        assets,
        view,
        // The bar sits in the container's right-hand reserve, six pixels inside
        // its edge; `draw_scrollbar` measures from eight pixels left of it.
        view.x + EXPERIMENTS_CONTAINER - 6 - 8,
        state.scroll,
        experiments_grid_height(),
    );
    experiments_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

pub fn click_experiments(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut ExperimentsState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = experiments_widgets(assets, ui).hit(mouse) {
        *focus = Some(id);
        return match id {
            EXPERIMENTS_DONE_ID | EXPERIMENTS_CANCEL_ID => Action::Pop,
            _ => Action::None,
        };
    }
    if experiments_scrollbar_at(assets, ui, state, mouse) {
        *focus = None;
        state.drag = ScrollDrag {
            active: true,
            y: mouse.1 as f64,
        };
        return Action::None;
    }
    if let Some(index) = experiment_at(assets, ui, state, mouse) {
        state.values[index] = !state.values[index];
        *focus = None;
    }
    Action::None
}

pub fn scroll_experiments(
    _assets: &Assets,
    _ui: Ui,
    state: &mut ExperimentsState,
    direction: f32,
) -> bool {
    let max = max_experiments_scroll();
    scroll_by(&mut state.scroll, direction, max);
    true
}

// ---------------------------------------------------------------------------
// Data Packs (`PackSelectionScreen` in data-pack mode)
// ---------------------------------------------------------------------------

const DATA_PACKS_HEADER: i32 = 49;
const DATA_PACKS_LIST_WIDTH: i32 = 200;
const DATA_PACKS_ROW: i32 = 36;
const DATA_PACKS_HEADER_ROW: i32 = 13;
/// `TransferableSelectionList.PackEntry.ICON_SIZE`.
const DATA_PACKS_ICON: i32 = 32;
/// `MAX_DESCRIPTION_WIDTH_PIXELS`: the description's wrap width, which the
/// scrollbar narrows by six pixels while it is visible.
const DATA_PACKS_DESCRIPTION_WIDTH: i32 = 157;
/// `PackEntry` draws the extended description at `-8355712`.
const DATA_PACKS_DESCRIPTION: u32 = 0xFF80_8080;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataPackList {
    Available,
    Selected,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataPacksState {
    pub available_scroll: i32,
    pub selected_scroll: i32,
    pub search: String,
    pub available_drag: ScrollDrag,
    pub selected_drag: ScrollDrag,
}

/// `PackSelectionScreen.loadPackIcon`: a pack's own `pack.png`, or
/// `DEFAULT_ICON` (`textures/misc/unknown_pack.png`) when it has none.
#[derive(Clone, Copy)]
enum DataPackIcon {
    /// The jar's `pack.png`, which the built-in pack keeps at its root.
    Vanilla,
    Unknown,
}

/// One row of the data pack screen. `PackSelectionModel.Entry.getExtendedDescription`
/// is `PackSource.decorate(description)`, which appends the source in brackets.
#[derive(Clone, Copy)]
struct DataPackDef {
    name: &'static str,
    description: &'static str,
    icon: DataPackIcon,
    /// `pack.source.*`: the suffix the description carries.
    source: &'static str,
}

/// The built-in pack every world keeps at the bottom of the selected list.
const VANILLA_DATA_PACK: DataPackDef = DataPackDef {
    name: "dataPack.vanilla.name",
    description: "dataPack.vanilla.description",
    icon: DataPackIcon::Vanilla,
    source: "pack.source.builtin",
};

/// The `PackSource.FEATURE` datapacks the 26.3 client ships. None of them has a
/// `pack.png` of its own, so all three show the unknown-pack icon.
const FEATURE_DATA_PACKS: [DataPackDef; 3] = [
    DataPackDef {
        name: "dataPack.minecart_improvements.name",
        description: "dataPack.minecart_improvements.description",
        icon: DataPackIcon::Unknown,
        source: "pack.source.feature",
    },
    DataPackDef {
        name: "dataPack.redstone_experiments.name",
        description: "dataPack.redstone_experiments.description",
        icon: DataPackIcon::Unknown,
        source: "pack.source.feature",
    },
    DataPackDef {
        name: "dataPack.trade_rebalance.name",
        description: "dataPack.trade_rebalance.description",
        icon: DataPackIcon::Unknown,
        source: "pack.source.feature",
    },
];

/// The rows of one list after the search box filtered them; vanilla matches the
/// id, the title and the extended description.
fn filtered_data_packs(
    assets: &Assets,
    state: &DataPacksState,
    list: DataPackList,
) -> Vec<&'static DataPackDef> {
    let query = state.search.trim().to_lowercase();
    let packs: &[DataPackDef] = match list {
        DataPackList::Available => &FEATURE_DATA_PACKS,
        DataPackList::Selected => std::slice::from_ref(&VANILLA_DATA_PACK),
    };
    packs
        .iter()
        .filter(|pack| {
            query.is_empty()
                || assets.text(pack.name).to_lowercase().contains(&query)
                || assets.text(pack.description).to_lowercase().contains(&query)
        })
        .collect()
}

fn data_pack_list_rect(ui: Ui, list: DataPackList) -> Rect {
    let x = match list {
        DataPackList::Available => ui.width / 2 - 215,
        DataPackList::Selected => ui.width / 2 + 15,
    };
    Rect::new(
        x,
        DATA_PACKS_HEADER,
        DATA_PACKS_LIST_WIDTH,
        (ui.height - DATA_PACKS_HEADER - 33).max(0),
    )
}

fn data_pack_row_top(index: usize, scroll: i32) -> i32 {
    DATA_PACKS_HEADER + FIRST_ENTRY + DATA_PACKS_HEADER_ROW + index as i32 * DATA_PACKS_ROW - scroll
}

fn data_pack_rows(assets: &Assets, state: &DataPacksState, list: DataPackList) -> usize {
    filtered_data_packs(assets, state, list).len()
}

fn data_pack_content(assets: &Assets, state: &DataPacksState, list: DataPackList) -> i32 {
    FIRST_ENTRY
        + DATA_PACKS_HEADER_ROW
        + data_pack_rows(assets, state, list) as i32 * DATA_PACKS_ROW
}

fn max_data_pack_scroll(assets: &Assets, ui: Ui, state: &DataPacksState, list: DataPackList) -> i32 {
    (data_pack_content(assets, state, list) - data_pack_list_rect(ui, list).h).max(0)
}

fn data_pack_scroll(state: &DataPacksState, list: DataPackList) -> i32 {
    match list {
        DataPackList::Available => state.available_scroll,
        DataPackList::Selected => state.selected_scroll,
    }
}

fn data_pack_drag(state: &mut DataPacksState, list: DataPackList) -> &mut ScrollDrag {
    match list {
        DataPackList::Available => &mut state.available_drag,
        DataPackList::Selected => &mut state.selected_drag,
    }
}

pub fn data_pack_scrollbar_at(
    assets: &Assets,
    ui: Ui,
    state: &DataPacksState,
    list: DataPackList,
    mouse: (i32, i32),
) -> bool {
    let rect = data_pack_list_rect(ui, list);
    scrollbar_at(
        rect,
        rect.x + rect.w - 8,
        data_pack_content(assets, state, list),
        mouse,
    )
}

pub fn drag_data_packs(assets: &Assets, ui: Ui, state: &mut DataPacksState, mouse_y: f64) {
    for list in [DataPackList::Available, DataPackList::Selected] {
        let content = data_pack_content(assets, state, list);
        let rect = data_pack_list_rect(ui, list);
        let scroll = match list {
            DataPackList::Available => &mut state.available_scroll,
            DataPackList::Selected => &mut state.selected_scroll,
        };
        let drag = match list {
            DataPackList::Available => &mut state.available_drag,
            DataPackList::Selected => &mut state.selected_drag,
        };
        if drag.active {
            drag_scroll(scroll, drag, rect, content, mouse_y);
        }
    }
}

pub fn data_packs_search_rect(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 - 100, 30, 200, 15)
}

pub fn data_packs_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let (left, right) = sub_buttons(ui);
    let y = sub_footer_y(ui);
    let mut widgets = Widgets::new();
    widgets.text_field(data_packs_search_rect(ui), DATA_PACKS_SEARCH_ID);
    widgets.button(
        Rect::new(left, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("pack.openFolder"),
        DATA_PACKS_OPEN_FOLDER_ID,
    );
    widgets.button(
        Rect::new(right, y, SUB_BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("gui.done"),
        DATA_PACKS_DONE_ID,
    );
    widgets
}

fn draw_data_pack_list(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    state: &DataPacksState,
    list: DataPackList,
    mouse: (i32, i32),
) {
    let rect = data_pack_list_rect(ui, list);
    menu::draw_list_background(painter, assets, rect);
    painter.push_clip(rect);
    let content_x = rect.x + CONTENT_PAD * 2;
    let content_right = rect.x + rect.w - CONTENT_PAD * 2;
    // `Available` / `Selected` header entry, bold and underlined.
    let label = assets.text(match list {
        DataPackList::Available => "pack.available.title",
        DataPackList::Selected => "pack.selected.title",
    });
    let width = assets.font.width_bold(&label);
    draw_underlined(
        painter,
        assets,
        &label,
        content_x + (content_right - content_x) / 2 - width / 2,
        rect.y + FIRST_ENTRY + CONTENT_PAD,
        WHITE,
    );
    let scroll = data_pack_scroll(state, list);
    // `PackEntry` narrows both text columns by six pixels while its list can
    // scroll, so the wrapped description never runs under the scrollbar.
    let scrolling = data_pack_content(assets, state, list) > rect.h;
    let width_limit = DATA_PACKS_DESCRIPTION_WIDTH - if scrolling { 6 } else { 0 };
    for (index, pack) in filtered_data_packs(assets, state, list).iter().enumerate() {
        let top = data_pack_row_top(index, scroll);
        if top + DATA_PACKS_ROW < rect.y || top > rect.y + rect.h {
            continue;
        }
        // `PackEntry.extractContent`: the 32x32 icon sits at the content
        // origin, the name starts 34 px in and 1 px down, and the extended
        // description wraps 12 px down the row.
        let content_y = top + CONTENT_PAD;
        let icon = Rect::new(content_x, content_y, DATA_PACKS_ICON, DATA_PACKS_ICON);
        let texture = match pack.icon {
            DataPackIcon::Vanilla => assets.textures.texture("pack.png"),
            DataPackIcon::Unknown => Some(assets.unknown_pack.clone()),
        };
        if let Some(texture) = texture {
            let src_w = texture.width.min(32) as f32;
            let src_h = texture.height.min(32) as f32;
            painter.rect(&texture, icon, [0.0, 0.0, src_w, src_h], WHITE, Filter::Nearest);
        }
        if icon.contains(mouse.0, mouse.1) {
            painter.fill(&assets.white, icon, 0xA090_9090);
        }
        let text_x = content_x + DATA_PACKS_ICON + CONTENT_PAD;
        assets.font.draw(
            painter,
            &assets.text(pack.name),
            text_x,
            content_y + 1,
            WHITE,
            true,
        );
        let name = assets.text(pack.description);
        let source = assets.text(pack.source);
        let description = assets.text_args("pack.nameAndSource", &[&name, &source]);
        for (line, text) in assets
            .font
            .wrap(&description, width_limit)
            .iter()
            .take(2)
            .enumerate()
        {
            assets.font.draw(
                painter,
                text,
                text_x,
                content_y + 12 + line as i32 * 9,
                DATA_PACKS_DESCRIPTION,
                true,
            );
        }
    }
    painter.pop_clip();
    draw_scrollbar(
        painter,
        assets,
        rect,
        rect.x + rect.w - 8,
        scroll,
        data_pack_content(assets, state, list),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_data_packs(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &DataPacksState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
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
        &assets.text("dataPack.title"),
        ui.width / 2,
        4,
        WHITE,
        true,
    );
    assets.font.draw_centered(
        &mut painter,
        &assets.text("pack.dropInfo"),
        ui.width / 2,
        17,
        0xFFAA_AAAA,
        true,
    );
    let hint = assets.text("gui.packSelection.search");
    draw_text_field(
        &mut painter,
        assets,
        data_packs_search_rect(ui),
        &state.search,
        Some(&hint),
        menu::SEARCH_HINT,
        true,
        focused == Some(DATA_PACKS_SEARCH_ID),
        state.search.chars().count(),
    );
    draw_data_pack_list(&mut painter, assets, ui, state, DataPackList::Available, mouse);
    draw_data_pack_list(&mut painter, assets, ui, state, DataPackList::Selected, mouse);
    data_packs_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

pub fn click_data_packs(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut DataPacksState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = data_packs_widgets(assets, ui).hit(mouse) {
        *focus = Some(id);
        return match id {
            // There is no world folder to open yet and data packs are not
            // read; Done leaves the page.
            DATA_PACKS_DONE_ID => Action::Pop,
            _ => Action::None,
        };
    }
    for list in [DataPackList::Available, DataPackList::Selected] {
        if data_pack_scrollbar_at(assets, ui, state, list, mouse) {
            *focus = None;
            *data_pack_drag(state, list) = ScrollDrag {
                active: true,
                y: mouse.1 as f64,
            };
            return Action::None;
        }
    }
    if *focus == Some(DATA_PACKS_SEARCH_ID) {
        *focus = None;
    }
    Action::None
}

pub fn scroll_data_packs(
    assets: &Assets,
    ui: Ui,
    state: &mut DataPacksState,
    direction: f32,
) -> bool {
    let available = max_data_pack_scroll(assets, ui, state, DataPackList::Available);
    let selected = max_data_pack_scroll(assets, ui, state, DataPackList::Selected);
    scroll_by(&mut state.available_scroll, direction, available);
    scroll_by(&mut state.selected_scroll, direction, selected);
    true
}

// ---------------------------------------------------------------------------
// Third-party online play warning (`SafetyScreen`)
// ---------------------------------------------------------------------------

pub const WARNING_CHECKBOX_ID: u32 = 500;
pub const WARNING_PROCEED_ID: u32 = 501;
pub const WARNING_BACK_ID: u32 = 502;

/// `WarningScreen`: 8 px between the stack's rows, 12 px of layout padding
/// around the message box, and 3 px of text padding inside its 1 px border.
const WARNING_SPACING: i32 = 8;
const WARNING_PADDING: i32 = 12;
const WARNING_TEXT_PAD: i32 = 3;
/// The checkbox row and the button row are both 20 px tall.
const WARNING_ROW_HEIGHT: i32 = 20;
const WARNING_BUTTON_WIDTH: i32 = 150;

/// Where `WarningScreen` puts the title, the message box, the checkbox and the
/// two footer buttons. `repositionElements` shrinks the message widget to the
/// wrapped text and `FrameLayout` centres the stack in the screen, so the whole
/// column is derived from the message's height.
struct WarningLayout {
    title_y: i32,
    message: Rect,
    checkbox: Rect,
    proceed: Rect,
    back: Rect,
}

fn warning_layout(assets: &Assets, ui: Ui) -> WarningLayout {
    let message_width = (ui.width - 100).max(120);
    let text_width = (message_width - 2 - 2 * WARNING_TEXT_PAD).max(16);
    let message = assets.text("multiplayerWarning.message");
    let lines = assets.font.wrap(&message, text_width).len().max(1) as i32;
    let message_height = lines * 9 + 2 * WARNING_TEXT_PAD + 2;
    let checkbox_label = assets.text("multiplayerWarning.check");
    let checkbox_width = widget::CHECKBOX_LABEL_GAP + assets.font.width(&checkbox_label);
    // The title, the message cell (widget plus its layout padding), the
    // checkbox and the buttons, spaced by `LinearLayout.spacing(8)`.
    let total = 9
        + WARNING_SPACING
        + message_height
        + 2 * WARNING_PADDING
        + WARNING_SPACING
        + WARNING_ROW_HEIGHT
        + WARNING_SPACING
        + WARNING_ROW_HEIGHT;
    let top = ((ui.height - total) / 2).max(0);
    let center = ui.width / 2;
    let cell_top = top + 9 + WARNING_SPACING;
    let checkbox_y = cell_top + message_height + 2 * WARNING_PADDING + WARNING_SPACING;
    let buttons_y = checkbox_y + WARNING_ROW_HEIGHT + WARNING_SPACING;
    let buttons_left = (ui.width - MULTIPLAYER_ROW_WIDTH) / 2;
    WarningLayout {
        title_y: top,
        message: Rect::new(
            center - message_width / 2,
            cell_top + WARNING_PADDING,
            message_width,
            message_height,
        ),
        checkbox: Rect::new(
            center - checkbox_width / 2,
            checkbox_y,
            checkbox_width,
            WARNING_ROW_HEIGHT,
        ),
        proceed: Rect::new(
            buttons_left,
            buttons_y,
            WARNING_BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
        back: Rect::new(
            buttons_left + WARNING_BUTTON_WIDTH + WARNING_SPACING,
            buttons_y,
            WARNING_BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
    }
}

pub fn warning_widgets(assets: &Assets, ui: Ui, checked: bool) -> Widgets {
    let layout = warning_layout(assets, ui);
    let mut widgets = Widgets::new();
    widgets.checkbox(
        layout.checkbox,
        assets.text("multiplayerWarning.check"),
        WARNING_CHECKBOX_ID,
        checked,
    );
    widgets.button(
        layout.proceed,
        assets.text("gui.proceed"),
        WARNING_PROCEED_ID,
    );
    widgets.button(layout.back, assets.text("gui.back"), WARNING_BACK_ID);
    widgets
}

#[allow(clippy::too_many_arguments)]
pub fn render_multiplayer_warning(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    checked: bool,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    menu::draw_background(&mut painter, assets, ui, panorama, fov_degrees, background, blur);
    let layout = warning_layout(assets, ui);
    // `SafetyScreen.TITLE` is the header styled bold.
    let title = assets.text("multiplayerWarning.header");
    let title_width = assets.font.width_bold(&title);
    assets.font.draw_bold(
        &mut painter,
        &title,
        ui.width / 2 - title_width / 2,
        layout.title_y,
        WHITE,
        true,
    );
    // `FittingMultiLineTextWidget`: a 1 px frame around a black panel, with the
    // wrapped message 3 px inside it and no centring.
    painter.fill(&assets.white, layout.message, 0xFFA0_A0A0);
    painter.fill(
        &assets.white,
        Rect::new(
            layout.message.x + 1,
            layout.message.y + 1,
            (layout.message.w - 2).max(0),
            (layout.message.h - 2).max(0),
        ),
        0xFF00_0000,
    );
    let text_width = (layout.message.w - 2 - 2 * WARNING_TEXT_PAD).max(16);
    let message = assets.text("multiplayerWarning.message");
    for (index, line) in assets.font.wrap(&message, text_width).iter().enumerate() {
        assets.font.draw(
            &mut painter,
            line,
            layout.message.x + 1 + WARNING_TEXT_PAD,
            layout.message.y + 1 + WARNING_TEXT_PAD + index as i32 * 9,
            WHITE,
            true,
        );
    }
    warning_widgets(assets, ui, checked).render(&mut painter, assets, mouse, focused);
}

pub fn click_multiplayer_warning(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    checked: &mut bool,
    focus: &mut Option<u32>,
) -> Action {
    let Some(Hit::Click(id)) = warning_widgets(assets, ui, *checked).hit(mouse) else {
        return Action::None;
    };
    *focus = Some(id);
    match id {
        WARNING_CHECKBOX_ID => {
            *checked = !*checked;
            Action::None
        }
        WARNING_PROCEED_ID => Action::ProceedMultiplayer(*checked),
        WARNING_BACK_ID => Action::Pop,
        _ => Action::None,
    }
}

/// `EditBox`: the 26.3 `widget/text_field` sprite (highlighted while focused),
/// value or hint inset 4 px, and a blinking caret at the edit position. Other
/// screens reuse it for their own 26.3 search boxes.
pub(crate) fn draw_text_field(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    text: &str,
    hint: Option<&str>,
    hint_color: u32,
    hint_italic: bool,
    focused: bool,
    cursor: usize,
) {
    draw_text_field_colored(
        painter, assets, rect, text, hint, hint_color, hint_italic, focused, cursor, TEXT,
    );
}

/// The same box with an explicit text colour: `IntegerRuleEntry` paints an
/// unparsable game-rule value red.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_field_colored(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    text: &str,
    hint: Option<&str>,
    hint_color: u32,
    hint_italic: bool,
    focused: bool,
    cursor: usize,
    text_color: u32,
) {
    let texture = if focused {
        &assets.text_field_highlighted
    } else {
        &assets.text_field
    };
    painter.nine_slice(texture, rect, 0.0, 0.0, 200, 20, 1, 1, WHITE);

    let inner_x = rect.x + 4;
    let inner_w = (rect.w - 8).max(1);
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    // Keep the caret in view: drop leading characters until the text up to the
    // caret fits, like `EditBox.displayPos`.
    let mut start = 0;
    if focused {
        while start < cursor {
            let prefix: String = chars[start..cursor].iter().collect();
            if assets.font.width(&prefix) <= inner_w {
                break;
            }
            start += 1;
        }
    }
    let shown: String = chars[start..].iter().collect();
    let text_y = rect.y + (rect.h - 8) / 2;
    painter.push_clip(Rect::new(inner_x, rect.y + 1, inner_w, rect.h - 2));
    if chars.is_empty() {
        // `EditBox` only draws the hint while the field is not focused.
        if !focused {
            if let Some(hint) = hint {
                if hint_italic {
                    assets.font.draw_italic(
                        painter,
                        hint,
                        inner_x,
                        text_y,
                        hint_color,
                        true,
                    );
                } else {
                    assets
                        .font
                        .draw(painter, hint, inner_x, text_y, hint_color, true);
                }
            }
        }
    } else {
        assets.font.draw(painter, &shown, inner_x, text_y, text_color, true);
    }
    if focused && caret_visible() {
        let prefix: String = chars[start..cursor].iter().collect();
        let carets = inner_x + assets.font.width(&prefix);
        if cursor == chars.len() {
            // `TextCursorUtils.extractAppendCursor`: with nothing after the
            // caret vanilla draws an underscore, not the insert bar.
            assets.font.draw(painter, "_", carets, text_y, text_color, true);
        } else {
            // `TextCursorUtils.extractInsertCursor`: a 1 px bar spanning the
            // text row from one pixel above it to one below.
            painter.fill(&assets.white, Rect::new(carets, text_y - 1, 1, 10), text_color);
        }
    }
    painter.pop_clip();
}

/// Vanilla's caret blinks 300 ms on, 300 ms off while a field is focused.
fn caret_visible() -> bool {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_millis() / 300) % 2 == 0
}

fn draw_search(painter: &mut Painter, assets: &Assets, ui: Ui) {
    // `SelectWorldScreen` passes `selectWorld.search` to the `EditBox`
    // constructor, whose component is the narration (screen-reader) label.
    // Only `setHint` draws grey placeholder text, and this screen never
    // calls it, so vanilla 1.20.1 draws an empty field here.
    draw_text_field(
        painter,
        assets,
        Rect::new(ui.width / 2 - SEARCH_WIDTH / 2, SEARCH_TOP, SEARCH_WIDTH, BUTTON_HEIGHT),
        "",
        None,
        HINT,
        false,
        false,
        0,
    );
}

pub fn render_create_world(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &CreateWorldState,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    // Create World uses the same background as every other submenu: the
    // panorama under `menu_background`'s 25 % layer, the whole screen
    // including the tab strip. `tab_selected.png` has a transparent middle, so
    // the open tab shows that layer at 75 % and gets no second wash of its own.
    menu::draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        fov_degrees,
        background,
        blur,
    );
    let widgets = create_world_widgets(assets, ui, state);
    // The same chrome as every other `MenuTabBar` page: the tab row flush
    // against the top of the screen, the section under it, and the footer line
    // two pixels above the 33 px footer.
    if let Some(bar) = menu::tab_bar_of(&widgets, CREATE_TAB_BASE, CREATE_TABS.len()) {
        menu::draw_tabbed_page_chrome(&mut painter, assets, ui, bar);
    } else {
        menu::draw_submenu_chrome(&mut painter, assets, ui);
    }
    match state.tab {
        0 => {
            let label = assets.text("selectWorld.enterName");
            let field = create_name_rect(ui);
            assets
                .font
                .draw(&mut painter, &label, field.x, game_top(ui), WHITE, true);
            draw_text_field(
                &mut painter,
                assets,
                create_name_rect(ui),
                &state.name,
                None,
                HINT,
                false,
                focused == Some(CREATE_NAME_ID),
                state.name_cursor,
            );
        }
        1 => {
            let label = assets.text("selectWorld.enterSeed");
            let field = create_seed_rect(ui);
            assets
                .font
                .draw(&mut painter, &label, field.x, world_top(ui) + 20 + ROW_GAP, WHITE, true);
            let hint = assets.text("selectWorld.seedInfo");
            draw_text_field(
                &mut painter,
                assets,
                create_seed_rect(ui),
                &state.seed,
                Some(&hint),
                HINT,
                false,
                focused == Some(CREATE_SEED_ID),
                state.seed_cursor,
            );
        }
        _ => {}
    }
    if state.tab == 1 {
        // The `SwitchGrid` labels are plain `StringWidget`s; only the small
        // right-hand ON/OFF cycle is clickable.
        let switches = world_top(ui) + 20 + ROW_GAP + 33 + ROW_GAP + 4;
        for (row, key) in ["selectWorld.mapFeatures", "selectWorld.bonusItems"]
            .iter()
            .enumerate()
        {
            let label = assets.text(*key);
            assets.font.draw(
                &mut painter,
                &label,
                ui.width / 2 - 155,
                switches + row as i32 * 24 + 6,
                WHITE,
                true,
            );
        }
    }
    widgets.render(&mut painter, assets, mouse, focused);
    widgets.render_tooltip(&mut painter, assets, mouse, ui);
}

pub fn click_create_world(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut CreateWorldState,
    focus: &mut Option<u32>,
) -> Action {
    let Some(Hit::Click(id)) = create_world_widgets(assets, ui, state).hit(mouse) else {
        return Action::None;
    };
    *focus = Some(id);
    match id {
        id if (CREATE_TAB_BASE..CREATE_TAB_BASE + 3).contains(&id) => {
            state.tab = (id - CREATE_TAB_BASE) as usize;
            Action::None
        }
        CREATE_NAME_ID => {
            state.name_cursor = state.name.chars().count();
            Action::None
        }
        CREATE_SEED_ID => {
            state.seed_cursor = state.seed.chars().count();
            Action::None
        }
        CREATE_GAME_MODE_ID => {
            state.game_mode = (state.game_mode + 1) % GAME_MODES.len();
            Action::None
        }
        CREATE_DIFFICULTY_ID if state.game_mode != 1 => {
            state.difficulty = (state.difficulty + 1) % DIFFICULTIES.len();
            Action::None
        }
        CREATE_CHEATS_ID if state.game_mode != 1 => {
            state.cheats = !state.cheats;
            Action::None
        }
        CREATE_WORLD_TYPE_ID => {
            state.world_type = (state.world_type + 1) % WORLD_TYPES.len();
            Action::None
        }
        // Only the flat and single-biome types have a preset editor, so the
        // button is disabled (and never hit) on the other generators.
        CREATE_CUSTOMIZE_ID => match customize_kind(state.world_type) {
            Some(_) => Action::Push(ScreenId::Customize),
            None => Action::None,
        },
        CREATE_MAP_FEATURES_ID => {
            state.structures = !state.structures;
            Action::None
        }
        CREATE_BONUS_ID => {
            state.bonus_chest = !state.bonus_chest;
            Action::None
        }
        CREATE_GAME_RULES_ID => Action::Push(ScreenId::GameRules),
        CREATE_EXPERIMENTS_ID => Action::Push(ScreenId::Experiments),
        CREATE_DATA_PACKS_ID => Action::Push(ScreenId::DataPacks),
        CREATE_CREATE_ID => Action::MissingScreen("selectWorld.create"),
        CREATE_CANCEL_ID => Action::Pop,
        _ => Action::None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::assets::Assets;

    fn assets() -> Assets {
        Assets::load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("assets")
    }

    fn ui() -> Ui {
        Ui {
            scale: 2,
            width: 854,
            height: 480,
        }
    }

    fn assert_rect(widgets: &Widgets, id: u32, x: i32, y: i32, w: i32, h: i32) {
        let rect = widgets.rect_of(id).unwrap_or_else(|| panic!("widget {id}"));
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (x, y, w, h), "widget {id}");
    }

    #[test]
    fn select_world_buttons_match_the_vanilla_footer() {
        let widgets = select_world_widgets(&assets(), ui());
        // width/2 = 427, height - 52 = 428, height - 28 = 452.
        assert_rect(&widgets, SELECT_ID, 273, 428, 150, 20);
        assert_rect(&widgets, CREATE_ID, 431, 428, 150, 20);
        assert_rect(&widgets, EDIT_ID, 273, 452, 72, 20);
        assert_rect(&widgets, DELETE_ID, 351, 452, 72, 20);
        assert_rect(&widgets, RECREATE_ID, 431, 452, 72, 20);
        assert_rect(&widgets, CANCEL_ID, 509, 452, 72, 20);
    }

    #[test]
    fn multiplayer_footer_is_two_308_px_rows() {
        let widgets = multiplayer_widgets(&assets(), ui());
        assert_rect(&widgets, MULTIPLAYER_JOIN_ID, 273, 428, 100, 20);
        assert_rect(&widgets, MULTIPLAYER_DIRECT_ID, 377, 428, 100, 20);
        assert_rect(&widgets, MULTIPLAYER_ADD_ID, 481, 428, 100, 20);
        assert_rect(&widgets, MULTIPLAYER_EDIT_ID, 273, 452, 74, 20);
        assert_rect(&widgets, MULTIPLAYER_DELETE_ID, 351, 452, 74, 20);
        assert_rect(&widgets, MULTIPLAYER_REFRESH_ID, 429, 452, 74, 20);
        assert_rect(&widgets, MULTIPLAYER_CANCEL_ID, 507, 452, 74, 20);
    }

    #[test]
    fn create_world_tabs_use_the_263_centred_tab_bar() {
        let state = CreateWorldState::default();
        let widgets = create_world_widgets(&assets(), ui(), &state);
        // 26.3 `MenuTabBar`: 372 px wide, each tab rounded to 124 px, nudged
        // right of the even-rounded centre to land where vanilla's fractional
        // centring puts the row.
        assert_rect(&widgets, CREATE_TAB_BASE, 242, 0, 124, 24);
        assert_rect(&widgets, CREATE_TAB_BASE + 1, 366, 0, 124, 24);
        assert_rect(&widgets, CREATE_TAB_BASE + 2, 490, 0, 124, 24);
        // 1/6 of 423 px leaves the name row at 75, then 13 px for the label.
        assert_rect(&widgets, CREATE_NAME_ID, 323, 88, 208, 20);
        assert_rect(&widgets, CREATE_GAME_MODE_ID, 322, 116, 210, 20);
    }

    #[test]
    fn create_world_tabs_show_their_own_rows() {
        let mut state = CreateWorldState::default();
        state.tab = 1;
        let world = create_world_widgets(&assets(), ui(), &state);
        // 1/6 of the 423 px body: the 117 px grid starts at y=75. Type and
        // Customize share a row; the switch grid follows the seed group.
        assert_rect(&world, CREATE_WORLD_TYPE_ID, 272, 75, 150, 20);
        assert_rect(&world, CREATE_CUSTOMIZE_ID, 432, 75, 150, 20);
        // The seed group spans both columns from the grid's left edge (one
        // pixel left of the old centre-154 box), and `SwitchGrid` starts one
        // row-spacing below its zero-high spacer row.
        assert_rect(&world, CREATE_SEED_ID, 272, 116, 308, 20);
        assert_rect(&world, CREATE_MAP_FEATURES_ID, 538, 148, 44, 20);
        assert_rect(&world, CREATE_BONUS_ID, 538, 172, 44, 20);
        assert!(world.rect_of(CREATE_GAME_MODE_ID).is_none());
        state.tab = 2;
        let more = create_world_widgets(&assets(), ui(), &state);
        assert_rect(&more, CREATE_GAME_RULES_ID, 322, 81, 210, 20);
        assert_rect(&more, CREATE_DATA_PACKS_ID, 322, 137, 210, 20);
    }

    #[test]
    fn hardcore_disables_difficulty_and_commands() {
        let assets = assets();
        let mut state = CreateWorldState::default();
        state.game_mode = 1;
        let widgets = create_world_widgets(&assets, ui(), &state);
        let ids = widgets.ids();
        assert!(!ids.contains(&CREATE_DIFFICULTY_ID));
        assert!(!ids.contains(&CREATE_CHEATS_ID));
        assert!(ids.contains(&CREATE_GAME_MODE_ID));

        // The disabled rows stay in place with Hard / OFF.
        let difficulty = widgets.rect_of(CREATE_DIFFICULTY_ID).unwrap();
        let cheats = widgets.rect_of(CREATE_CHEATS_ID).unwrap();
        assert_eq!((difficulty.x, difficulty.y), (322, 144));
        assert_eq!((cheats.x, cheats.y), (322, 172));

        // Clicking were they are does not change the stored values.
        let before = (state.difficulty, state.cheats);
        let mut focus = None;
        let _ = click_create_world(
            &assets,
            ui(),
            (difficulty.x + 2, difficulty.y + 2),
            &mut state,
            &mut focus,
        );
        let _ = click_create_world(
            &assets,
            ui(),
            (cheats.x + 2, cheats.y + 2),
            &mut state,
            &mut focus,
        );
        assert_eq!((state.difficulty, state.cheats), before);
    }

    #[test]
    fn third_party_warning_centres_its_stack() {
        let assets = assets();
        let ui = Ui {
            scale: 2,
            width: 821,
            height: 894,
        };
        let layout = warning_layout(&assets, ui);
        // `WarningScreen`: a centred column — bold title, the 100 px inset
        // message box, the checkbox row, then two 150x20 buttons 8 px apart.
        // `WarningScreen` sizes the message widget to `width - 100`; its 1 px
        // border is drawn one pixel inside that, as in the vanilla capture.
        assert_eq!(layout.message.w, ui.width - 100);
        assert_eq!(layout.message.x, (ui.width - layout.message.w) / 2);
        assert_eq!(layout.message.h, 3 * 9 + 2 * 3 + 2, "three wrapped lines");
        assert_eq!((layout.proceed.w, layout.proceed.h), (150, 20));
        assert_eq!(layout.back.x, layout.proceed.x + 158);
        assert_eq!(layout.proceed.x, (ui.width - 308) / 2);
        assert_eq!(layout.checkbox.x + layout.checkbox.w / 2, ui.width / 2);
        assert_eq!(layout.proceed.y, layout.checkbox.y + 20 + 8);
        let stack = layout.proceed.y + 20 - layout.title_y;
        assert_eq!(layout.title_y, (ui.height - stack) / 2);
    }

    #[test]
    fn warning_checkbox_toggles_and_the_buttons_decide() {
        let assets = assets();
        let ui = Ui {
            scale: 2,
            width: 821,
            height: 894,
        };
        let widgets = warning_widgets(&assets, ui, false);
        let checkbox = widgets.rect_of(WARNING_CHECKBOX_ID).expect("checkbox");
        let proceed = widgets.rect_of(WARNING_PROCEED_ID).expect("Proceed");
        let back = widgets.rect_of(WARNING_BACK_ID).expect("Back");
        let mut checked = false;
        let mut focus = None;
        // The label is part of the control: clicking it toggles the box too.
        let label_x = checkbox.x + widget::CHECKBOX_LABEL_GAP + 2;
        let action = click_multiplayer_warning(
            &assets,
            ui,
            (label_x, checkbox.y + 4),
            &mut checked,
            &mut focus,
        );
        assert_eq!(action, Action::None);
        assert!(checked);
        assert_eq!(focus, Some(WARNING_CHECKBOX_ID));
        let action = click_multiplayer_warning(
            &assets,
            ui,
            (proceed.x + 4, proceed.y + 4),
            &mut checked,
            &mut focus,
        );
        assert_eq!(action, Action::ProceedMultiplayer(true));
        let action = click_multiplayer_warning(
            &assets,
            ui,
            (back.x + 4, back.y + 4),
            &mut checked,
            &mut focus,
        );
        assert_eq!(action, Action::Pop);
    }

    #[test]
    fn create_world_defaults_are_vanillas() {
        let state = CreateWorldState::default();
        assert_eq!(state.tab, 0);
        assert_eq!(state.game_mode, 0);
        assert_eq!(state.difficulty, 2);
        assert!(!state.cheats);
        assert_eq!(state.world_type, 0);
        assert!(state.structures);
        assert!(!state.bonus_chest);
    }

    #[test]
    fn customize_is_only_enabled_for_flat_and_single_biome() {
        let assets = assets();
        for (world_type, enabled) in [(0usize, false), (1, true), (2, false), (3, false), (4, true)] {
            let mut state = CreateWorldState::default();
            state.tab = 1;
            state.world_type = world_type;
            let widgets = create_world_widgets(&assets, ui(), &state);
            assert_eq!(
                widgets.ids().contains(&CREATE_CUSTOMIZE_ID),
                enabled,
                "world type {world_type}"
            );
            // The button keeps its place whether it is enabled or not.
            assert_rect(&widgets, CREATE_CUSTOMIZE_ID, 432, 75, 150, 20);
            let mut focus = None;
            let action = click_create_world(&assets, ui(), (434, 77), &mut state, &mut focus);
            if enabled {
                assert_eq!(action, Action::Push(ScreenId::Customize));
            } else {
                assert_eq!(action, Action::None, "a disabled Customize takes no click");
            }
        }
        assert_eq!(customize_kind(1), Some(CustomizeKind::Flat));
        assert_eq!(customize_kind(4), Some(CustomizeKind::SingleBiome));
        assert_eq!(customize_kind(0), None);
    }

    #[test]
    fn create_world_sub_screens_open_their_pages() {
        let assets = assets();
        let mut state = CreateWorldState::default();
        state.tab = 2;
        let mut focus = None;
        for (id, screen) in [
            (CREATE_GAME_RULES_ID, ScreenId::GameRules),
            (CREATE_EXPERIMENTS_ID, ScreenId::Experiments),
            (CREATE_DATA_PACKS_ID, ScreenId::DataPacks),
        ] {
            let rect = create_world_widgets(&assets, ui(), &state)
                .rect_of(id)
                .unwrap_or_else(|| panic!("widget {id}"));
            let action = click_create_world(
                &assets,
                ui(),
                (rect.x + 2, rect.y + 2),
                &mut state,
                &mut focus,
            );
            assert_eq!(action, Action::Push(screen), "widget {id}");
        }
    }

    #[test]
    fn flat_customize_disables_remove_until_a_layer_is_selected() {
        let assets = assets();
        let ui = ui();
        let mut state = CustomizeState::default();
        let widgets = customize_widgets(&assets, ui, CustomizeKind::Flat, &state);
        // `CreateFlatWorldScreen`: 64 px footer, Remove Layer | Presets over
        // Done | Cancel, 4 px apart.
        assert_rect(&widgets, CUSTOMIZE_REMOVE_LAYER_ID, 273, 426, 150, 20);
        assert_rect(&widgets, CUSTOMIZE_PRESETS_ID, 431, 426, 150, 20);
        assert_rect(&widgets, CUSTOMIZE_DONE_ID, 273, 450, 150, 20);
        assert_rect(&widgets, CUSTOMIZE_CANCEL_ID, 431, 450, 150, 20);
        assert!(!widgets.ids().contains(&CUSTOMIZE_REMOVE_LAYER_ID));

        // The layer list starts under the 33 px header and its 13 px row, so
        // the top layer's 24 px slot is 48..72; clicking it selects it.
        let mut focus = None;
        // The list is full-width but its entries are 220 px rows centred on
        // the screen, so a click at the left edge selects nothing.
        click_customize(
            &assets,
            ui,
            (100, 55),
            CustomizeKind::Flat,
            &mut state,
            &mut focus,
        );
        assert_eq!(state.selected_layer, None);
        let action = click_customize(
            &assets,
            ui,
            (400, 55),
            CustomizeKind::Flat,
            &mut state,
            &mut focus,
        );
        assert_eq!(action, Action::None);
        assert_eq!(state.selected_layer, Some(0));
        let widgets = customize_widgets(&assets, ui, CustomizeKind::Flat, &state);
        assert!(widgets.ids().contains(&CUSTOMIZE_REMOVE_LAYER_ID));

        click_customize(
            &assets,
            ui,
            (275, 428),
            CustomizeKind::Flat,
            &mut state,
            &mut focus,
        );
        assert_eq!(state.layers.len(), 2);
        assert_eq!(state.selected_layer, None);
    }

    #[test]
    fn flat_customize_selects_and_reports_layer_heights() {
        let assets = assets();
        let state = CustomizeState::default();
        assert_eq!(state.layers.len(), 3);
        assert_eq!(
            height_label(&assets, &state, 0),
            assets.text("createWorld.customize.flat.layer.top").replace("%s", "1")
        );
        assert_eq!(
            height_label(&assets, &state, 1),
            assets.text("createWorld.customize.flat.layer").replace("%s", "2")
        );
        assert_eq!(
            height_label(&assets, &state, 2),
            assets.text("createWorld.customize.flat.layer.bottom").replace("%s", "1")
        );
        // Three 24 px rows and the 13 px header do not overflow the list.
        assert_eq!(max_layer_scroll(ui(), &state), 0);
    }

    #[test]
    fn single_biome_customize_filters_biomes_and_selects() {
        let assets = assets();
        let ui = ui();
        let mut state = CustomizeState::default();
        state.biome_search = "desert".to_owned();
        let filtered = filtered_biomes(&assets, &state);
        assert_eq!(filtered.len(), 1, "only Desert contains `desert`");
        assert!(assets.text(BIOMES[filtered[0]]).contains("Desert"));

        let widgets = customize_widgets(&assets, ui, CustomizeKind::SingleBiome, &state);
        // `CreateBuffetWorldScreen`: title over a 200x15 search box in the
        // 40 px header, Done | Cancel in the 33 px footer.
        assert_rect(&widgets, CUSTOMIZE_BIOME_SEARCH_ID, 326, 19, 200, 15);
        assert_rect(&widgets, CUSTOMIZE_DONE_ID, 273, 454, 150, 20);
        assert_rect(&widgets, CUSTOMIZE_CANCEL_ID, 431, 454, 150, 20);

        // First filtered row is at 40 + 2, 15 px tall.
        let mut focus = None;
        click_customize(
            &assets,
            ui,
            (400, 44),
            CustomizeKind::SingleBiome,
            &mut state,
            &mut focus,
        );
        assert_eq!(state.biome, filtered[0]);
    }

    #[test]
    fn game_rules_toggle_and_search() {
        let assets = assets();
        let ui = ui();
        let mut state = GameRulesState::default();
        let index = GAME_RULES
            .iter()
            .position(|rule| rule.key == "gamerule.doImmediateRespawn")
            .expect("rule");
        assert_eq!(state.values[index], GameRuleValue::Bool(false));

        let rows = visible_game_rule_rows(&assets, &state);
        let row = rows
            .iter()
            .position(|row| *row == GameRuleRow::Rule(index))
            .expect("visible rule");
        let switch = rule_switch_rect(ui, rule_row_top(ui, row, 0));
        let mut focus = None;
        click_game_rules(
            &assets,
            ui,
            (switch.x + 2, switch.y + 2),
            &mut state,
            &mut focus,
        );
        assert_eq!(state.values[index], GameRuleValue::Bool(true));

        // The search keeps the category header of every matching rule and
        // drops the rest. It matches the translated label, not the rule id.
        state.search = "advance time".to_owned();
        let rows = visible_game_rule_rows(&assets, &state);
        assert_eq!(
            rows.iter()
                .filter(|row| matches!(row, GameRuleRow::Rule(_)))
                .count(),
            1
        );
        assert!(matches!(rows[0], GameRuleRow::Category(_)));

        let widgets = game_rules_widgets(&assets, ui);
        assert_rect(&widgets, GAME_RULES_SEARCH_ID, 327, 17, 200, 15);
        assert_rect(&widgets, GAME_RULES_DONE_ID, 273, 454, 150, 20);
        assert_rect(&widgets, GAME_RULES_CANCEL_ID, 431, 454, 150, 20);
    }

    #[test]
    fn experiments_toggle_switches() {
        let assets = assets();
        let ui = ui();
        let mut state = ExperimentsState::default();
        let switch = experiment_switch_rect(&assets, ui, &state, 0);
        assert!(switch.y >= experiments_view(&assets, ui).y);
        assert!(
            switch.x + switch.w
                <= experiments_grid_left(&assets, ui) + EXPERIMENTS_GRID_WIDTH
        );
        let mut focus = None;
        click_experiments(
            &assets,
            ui,
            (switch.x + 2, switch.y + 2),
            &mut state,
            &mut focus,
        );
        assert!(state.values[0]);

        let widgets = experiments_widgets(&assets, ui);
        assert_rect(&widgets, EXPERIMENTS_DONE_ID, 273, 454, 150, 20);
        assert_rect(&widgets, EXPERIMENTS_CANCEL_ID, 431, 454, 150, 20);
    }

    #[test]
    fn data_pack_lists_match_the_pack_selection_geometry() {
        let assets = assets();
        let ui = ui();
        let state = DataPacksState::default();
        assert_eq!(data_pack_rows(&assets, &state, DataPackList::Selected), 1);
        // The three feature datapacks the client ships are the available ones.
        assert_eq!(data_pack_rows(&assets, &state, DataPackList::Available), 3);
        let selected = data_pack_list_rect(ui, DataPackList::Selected);
        let available = data_pack_list_rect(ui, DataPackList::Available);
        assert_eq!((selected.x, selected.y, selected.w), (442, 49, 200));
        assert_eq!(available.x, 212);
        // The first selected row sits under the 13 px header at 64.
        assert_eq!(data_pack_row_top(0, 0), 64);

        let widgets = data_packs_widgets(&assets, ui);
        assert_rect(&widgets, DATA_PACKS_SEARCH_ID, 327, 30, 200, 15);
        assert_rect(&widgets, DATA_PACKS_OPEN_FOLDER_ID, 273, 454, 150, 20);
        assert_rect(&widgets, DATA_PACKS_DONE_ID, 431, 454, 150, 20);
    }

    #[test]
    fn superflat_presets_use_the_263_layout_and_apply_layers() {
        let assets = assets();
        let ui = ui();
        let mut state = PresetsState::default();
        let widgets = presets_widgets(&assets, ui, &state);
        // `PresetFlatWorldScreen` keeps its 1.20.1 footer: the 150 px pair at
        // height - 28, with Use Preset disabled until something is selected.
        assert_rect(&widgets, PRESETS_CANCEL_ID, 432, 452, 150, 20);
        assert!(!widgets.ids().contains(&PRESETS_USE_ID));

        // The preset list starts at y = 80 and its rows are 220 px wide.
        let mut customize = CustomizeState::default();
        let mut focus = None;
        click_presets(
            &assets,
            ui,
            (400, 82),
            &mut state,
            &mut customize,
            &mut focus,
        );
        assert_eq!(state.selected, Some(0));
        assert!(state.list_focused);
        assert_eq!(
            state.export,
            "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;minecraft:plains"
        );
        // Clicking the export box above the list greys the selection border.
        click_presets(
            &assets,
            ui,
            (100, 45),
            &mut state,
            &mut customize,
            &mut focus,
        );
        assert!(!state.list_focused);
        assert_eq!(state.selected, Some(0), "the box click keeps the preset");
        assert!(presets_widgets(&assets, ui, &state)
            .ids()
            .contains(&PRESETS_USE_ID));

        let action = click_presets(
            &assets,
            ui,
            (310, 454),
            &mut state,
            &mut customize,
            &mut focus,
        );
        assert_eq!(action, Action::Pop);
        assert_eq!(customize.layers.len(), 3);
        assert_eq!(customize.layers[0].block, "block.minecraft.grass_block");
        assert_eq!(customize.layers[2].block, "block.minecraft.bedrock");
    }

    /// `CreateBuffetWorldScreen.init` selects Plains, and `setSelected` scrolls
    /// it just far enough into view, so the editor does not open at the top of
    /// the alphabet.
    #[test]
    fn single_biome_opens_scrolled_to_plains() {
        let state = CustomizeState::default();
        let scroll = initial_biome_scroll(ui());
        assert!(scroll > 0);
        let list = customize_list_rect(ui(), CustomizeKind::SingleBiome);
        let plains = BIOMES
            .iter()
            .position(|key| *key == "biome.minecraft.plains")
            .unwrap();
        let top = biome_row_top(ui(), plains, scroll);
        assert!(top >= list.y, "Plains starts inside the list");
        assert!(top + CUSTOMIZE_BIOME_ROW <= list.y + list.h);
        // The scrollbar sits beside the 220 px rows, not at the screen edge.
        let assets = assets();
        let max = max_biome_scroll(ui(), &assets, &state);
        let mut state = state;
        state.biome_scroll = max;
        let list = customize_list_rect(ui(), CustomizeKind::SingleBiome);
        let bar_x = customize_row_x(ui()) + CUSTOMIZE_ROW_WIDTH + 8;
        assert!(biome_scrollbar_at(
            &assets,
            ui(),
            &state,
            (bar_x + 2, list.y + 4)
        ));
    }

    #[test]
    fn customize_scroll_lists_clamp_their_offsets() {
        let assets = assets();
        let ui = ui();
        let mut state = CustomizeState::default();
        for _ in 0..100 {
            scroll_customize(&assets, ui, CustomizeKind::SingleBiome, &mut state, -1.0);
        }
        assert_eq!(
            state.biome_scroll,
            max_biome_scroll(ui, &assets, &state),
            "biome list stops at its end"
        );
        for _ in 0..100 {
            scroll_customize(&assets, ui, CustomizeKind::SingleBiome, &mut state, 1.0);
        }
        assert_eq!(state.biome_scroll, 0);
    }

    /// Every list scrollbar is `AbstractScrollArea`'s: a press on the 6 px track
    /// starts a thumb drag, and a drag past the list jumps to its end.
    #[test]
    fn scrollbar_presses_start_a_drag_on_every_list() {
        let assets = assets();
        // The lists only overflow at the 854x480 window's 427x240 GUI.
        let ui = Ui {
            scale: 2,
            width: 427,
            height: 240,
        };
        let row_x = customize_row_x(ui);
        let bar_x = row_x + CUSTOMIZE_ROW_WIDTH + 9;

        let mut presets = PresetsState::default();
        let mut focus = None;
        let mut customize = CustomizeState::default();
        let list = presets_list_rect(ui);
        assert!(presets_scrollbar_at(ui, (bar_x, list.y + 4)));
        click_presets(
            &assets,
            ui,
            (bar_x, list.y + 4),
            &mut presets,
            &mut customize,
            &mut focus,
        );
        assert!(presets.drag.active, "preset scrollbar captures the drag");
        assert_eq!(presets.selected, None, "the track is not a row");
        drag_presets(ui, &mut presets, (list.y + list.h + 40) as f64);
        assert_eq!(presets.scroll, max_presets_scroll(ui));

        let mut rules = GameRulesState::default();
        let rules_list = game_rules_list_rect(ui);
        assert!(game_rules_scrollbar_at(
            &assets,
            ui,
            &rules,
            (rule_row_x(ui) + RULES_ROW_WIDTH + 9, rules_list.y + 4)
        ));
        rules.drag = ScrollDrag {
            active: true,
            y: rules_list.y as f64,
        };
        drag_game_rules(&assets, ui, &mut rules, (rules_list.y + rules_list.h + 40) as f64);
        assert_eq!(rules.scroll, max_game_rules_scroll(ui, &assets, &rules));

        // Releasing the button ends every capture.
        release_scroll_drags(
            &mut customize,
            &mut presets,
            &mut rules,
            &mut ExperimentsState::default(),
            &mut DataPacksState::default(),
        );
        assert!(!presets.drag.active);
        assert!(!rules.drag.active);
    }

    /// The rule table is 26.3's whole `GameRules` registry, sorted the way
    /// `RuleList` shows it: by category, then by rule id.
    #[test]
    fn game_rules_table_matches_the_263_registry() {
        assert_eq!(GAME_RULES.len(), 59);
        assert_eq!(
            GAME_RULES
                .iter()
                .filter(|rule| matches!(rule.kind, GameRuleKind::Int { .. }))
                .count(),
            12
        );
        for window in GAME_RULES.windows(2) {
            let (a, b) = (&window[0], &window[1]);
            assert!(
                (a.category, a.id) < (b.category, b.id),
                "{} is out of order",
                b.id
            );
        }
        // Both the renamed and the original keys appear, and every one of them
        // is present in the shipped English locale.
        let assets = assets();
        assert!(GAME_RULES.iter().any(|rule| rule.key == "gamerule.doDaylightCycle"));
        assert!(GAME_RULES
            .iter()
            .any(|rule| rule.key == "gamerule.minecraft.fire_spread_radius_around_player"));
        for rule in GAME_RULES {
            assert!(
                !assets.text(rule.key).starts_with("gamerule."),
                "{} has no translation",
                rule.key
            );
        }
    }

    /// Integer rules edit through their 44x20 box, which keeps out-of-range
    /// text so the row paints it red until it parses.
    #[test]
    fn integer_game_rules_parse_their_edit_box() {
        let index = GAME_RULES
            .iter()
            .position(|rule| rule.id == "players_sleeping_percentage")
            .expect("rule");
        let mut state = GameRulesState::default();
        assert_eq!(state.values[index], GameRuleValue::Int("100".to_owned()));
        state.editing = Some(index);
        type_game_rule(&mut state, None, true);
        type_game_rule(&mut state, None, true);
        type_game_rule(&mut state, None, true);
        assert_eq!(state.values[index], GameRuleValue::Int(String::new()));
        assert!(rule_int_in_range(&GAME_RULES[index], "").is_none());
        type_game_rule(&mut state, Some("9"), false);
        type_game_rule(&mut state, Some("0x"), false);
        assert_eq!(state.values[index], GameRuleValue::Int("90".to_owned()));
        assert_eq!(rule_int_in_range(&GAME_RULES[index], "90"), Some(90));
    }
}
