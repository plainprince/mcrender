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
use crate::gfx::{Frame, Painter, PanoramaFaces};
use crate::gui::menu::{self, Action, ScreenId};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{self, Hit, Widgets};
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
    "selectWorld.mapType.normal",
    "generator.minecraft.flat",
    "generator.minecraft.large_biomes",
    "generator.minecraft.amplified",
    "generator.minecraft.single_biome_surface",
];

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
    Rect::new(
        ui.width / 2 - 154,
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
            widgets.button(
                Rect::new(center + 5, top, 150, BUTTON_HEIGHT),
                assets.text("selectWorld.customizeType"),
                CREATE_CUSTOMIZE_ID,
            );
            widgets.text_field(create_seed_rect(ui), CREATE_SEED_ID);
            // `SwitchGrid`: a 266 px label cell and a right-aligned 44 px
            // ON/OFF cycle, with 4 px between the two rows.
            let switches = top + 20 + ROW_GAP + 33 + ROW_GAP;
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
    widgets.button(
        Rect::new(center - 154, ui.height - 28, 150, BUTTON_HEIGHT),
        assets.text("selectWorld.create"),
        CREATE_CREATE_ID,
    );
    widgets.button(
        Rect::new(center + 4, ui.height - 28, 150, BUTTON_HEIGHT),
        assets.text("gui.cancel"),
        CREATE_CANCEL_ID,
    );
    widgets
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
        assets.font.draw(painter, &shown, inner_x, text_y, TEXT, true);
    }
    if focused && caret_visible() {
        let prefix: String = chars[start..cursor].iter().collect();
        let carets = inner_x + assets.font.width(&prefix);
        if cursor == chars.len() {
            // `TextCursorUtils.extractAppendCursor`: with nothing after the
            // caret vanilla draws an underscore, not the insert bar.
            assets.font.draw(painter, "_", carets, text_y, TEXT, true);
        } else {
            // `TextCursorUtils.extractInsertCursor`: a 1 px bar spanning the
            // text row from one pixel above it to one below.
            painter.fill(&assets.white, Rect::new(carets, text_y - 1, 1, 10), TEXT);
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
        let switches = world_top(ui) + 20 + ROW_GAP + 33 + ROW_GAP;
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
        CREATE_CUSTOMIZE_ID => Action::MissingScreen("selectWorld.customizeType"),
        CREATE_MAP_FEATURES_ID => {
            state.structures = !state.structures;
            Action::None
        }
        CREATE_BONUS_ID => {
            state.bonus_chest = !state.bonus_chest;
            Action::None
        }
        CREATE_GAME_RULES_ID => Action::MissingScreen("selectWorld.gameRules"),
        CREATE_EXPERIMENTS_ID => Action::MissingScreen("selectWorld.experiments"),
        CREATE_DATA_PACKS_ID => Action::MissingScreen("selectWorld.dataPacks"),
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
        assert_rect(&world, CREATE_SEED_ID, 273, 116, 308, 20);
        assert_rect(&world, CREATE_MAP_FEATURES_ID, 538, 144, 44, 20);
        assert_rect(&world, CREATE_BONUS_ID, 538, 168, 44, 20);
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
}
