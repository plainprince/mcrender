//! Options, Video Settings and Language screens.
//!
//! Layout constants come from the decompiled 1.20.1 screens and were checked
//! against a live 1.20.1 window at GUI scale 3:
//! * `OptionsScreen`: title at `y = 15`; the grid is top-aligned at
//!   `height/6 - 12`; cells are 160x24 (150x20 widget + 5 px horizontal
//!   padding and 4 px bottom padding); a 30 px spacer row separates FOV/Online
//!   from the grid; `Done` is 200x20 at `grid + 126`.
//! * `OptionsSubScreen`: a 33 px header and footer, with the original title
//!   at `y = 20` and the first 150x20 row at `y = 36` (3 px below the
//!   separator), 25 px apart. The
//!   two footer buttons (of which there are two in accessibility and video)
//!   are 150 px wide at `height - 26`, 10 px apart. Two-pixel separator
//!   strips sit at `y = 31` and `height - 33`.
//! * `LanguageSelectScreen`: same header/footer chrome; warning at
//!   `height - 56`.
//!
//! `SoundOptionsScreen` (Music & Sounds) keeps 1.20.1's `OptionsList`: a
//! full-width 310x20 Master Volume row at `y = 36`, then the other nine
//! `SoundSource`s two per 25 px row, with `percent_value` / `off` labels.
//!
//! The renderer has no world and no real Minecraft version, so Video Settings
//! is a custom Sodium-style page with tabs, a staged copy of the settings and
//! `Apply` / `Done` buttons instead of vanilla's immediate-apply cycle rows.

use std::sync::Arc;

use crate::assets::Assets;
use crate::gfx::{BackendKind, Filter, Frame, Painter, PanoramaFaces};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{Hit, Widgets};
use crate::gui::{Rect, Ui};
use crate::settings::{MAX_FPS_UNLIMITED, Settings, FOV_MAX, FOV_MIN};

const WHITE: u32 = 0xFFFF_FFFF;
const GREY: u32 = 0xFFAA_AAAA;
const DONE_ID: u32 = 90;
const APPLY_ID: u32 = 91;
/// The Video Settings "Debug" toggle (General tab, below VSync).
const DEBUG_ID: u32 = 3;
const ONLINE_ID: u32 = 95;
const FOV_ID: u32 = 96;
const TAB_BASE: u32 = 100;
const ROW_HEIGHT: i32 = 25;
/// 26.3 `LanguageSelectScreen`: `HeaderAndFooterLayout` with a 53 px footer and
/// a header of `12 + 9 + 15 = 36` px (title, gap, search box);
/// `LanguageSelectionList` is an `ObjectSelectionList` with `itemHeight = 18`
/// and `getRowWidth() = 220 + 50`. Widgets are 20 px tall, so the row's own
/// text is `getContentYMiddle() - 4` down the row.
const LANGUAGE_ROW: i32 = 18;
const LANGUAGE_HEADER: i32 = 36;
const LANGUAGE_FOOTER: i32 = 53;
const LANGUAGE_ROW_WIDTH: i32 = 270;
/// `AbstractSelectionList.getFirstEntryY` is the list's top edge plus two.
const LANGUAGE_FIRST_ROW: i32 = 2;
const LANGUAGE_SEARCH_TOP: i32 = 17;
const LANGUAGE_SEARCH_WIDTH: i32 = 200;
const LANGUAGE_SEARCH_HEIGHT: i32 = 15;
/// `WARNING_LABEL`'s `0xFFBABABA` (the component's `withColor(-4539718)`).
const WARNING_GREY: u32 = 0xFFBA_BABA;
/// `EditBox.SEARCH_HINT_STYLE`: `ChatFormatting.GRAY` plus italic. Italic is
/// drawn by slanting the glyph quads ([`Font::draw_italic`]), not by a second
/// bitmap face.
pub(crate) const SEARCH_HINT: u32 = 0xFFAA_AAAA;
const LANGUAGE_FONT_ID: u32 = 92;
/// The Language and Resource Packs search boxes are widgets like any other, so
/// Tab reaches them and a click on another control takes their focus away.
pub const LANGUAGE_SEARCH_ID: u32 = 94;
const VIDEO_TOP: i32 = 64;
const PANEL_WIDTH: i32 = 310;
// Modern `HeaderAndFooterLayout` and `OptionsList` proportions.
const SUB_HEADER: i32 = 33;
pub(crate) const SUB_FOOTER: i32 = 33;
/// `MenuTabBar`'s 24 px tab row, which every tabbed page puts flush against the
/// top of the screen.
pub(crate) const TAB_ROW_HEIGHT: i32 = 24;
// Original 1.20.1 title/list positions, kept while the modern section
// backgrounds and footer are drawn behind them. The content starts three
// pixels below the header separator's bottom edge, matching the visible
// section padding in the game.
const SUB_TITLE_Y: i32 = 20;
const SUB_DONE_WIDTH: i32 = 150;

/// Vanilla 1.20.1's grid, in the order the game adds the rows (FOV and
/// Online live in their own top row, above the grid). Entries other than Video
/// Settings and Language are placeholders for screens this renderer does not
/// implement yet.
const OPTIONS_ENTRIES: [&str; 10] = [
    "options.skinCustomisation",
    "options.sounds",
    "options.video",
    "options.controls",
    "options.language",
    "options.chat",
    "options.resourcepack",
    "options.accessibility",
    // 26.3 puts Telemetry Data in this cell. This renderer has no telemetry,
    // and its own page has to live in the grid somewhere, so the MCRender
    // page takes that slot: Credits & Attribution then stays in the cell
    // vanilla draws it in and every other label matches the game.
    "MCRender...",
    "options.credits_and_attribution",
];
/// Vertical pitch of the Options grid: a 20 px cell plus 4 px bottom padding.
const OPTION_SPACING: i32 = 24;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScreenId {
    Options,
    /// `SoundOptionsScreen`: the Music & Sound Options page.
    Sound,
    Video,
    Language,
    Accessibility,
    /// `PackSelectionScreen`: the resource pack lists.
    ResourcePack,
    /// This renderer's tabbed settings page: accounts and assets.
    McRender,
    /// First launch, before any account exists: offline or Microsoft.
    FirstAccount,
    /// `SelectWorldScreen`: the singleplayer world list.
    Singleplayer,
    /// `JoinMultiplayerScreen`: the multiplayer server list.
    Multiplayer,
    /// `CreateWorldScreen`: the tabbed new-world form.
    CreateWorld,
    /// `CreateFlatWorldScreen` or `CreateBuffetWorldScreen`, depending on the
    /// world type the Customize button was pressed on.
    Customize,
    /// `WorldCreationGameRulesScreen`: the game-rule editor.
    GameRules,
    /// `ExperimentsScreen`: the feature-pack toggles.
    Experiments,
    /// `PackSelectionScreen` for the world's data packs.
    DataPacks,
    /// `PresetFlatWorldScreen`: the superflat preset list.
    Presets,
    /// `SafetyScreen`: the third-party online play warning shown before the
    /// server list.
    MultiplayerWarning,
    /// A screen vanilla has but this renderer has not implemented. The title
    /// is stored in `App::missing_screen`.
    Missing,
}


#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    None,
    Push(ScreenId),
    /// `SafetyScreen`'s Proceed: store "Do not show this screen again" when it
    /// is ticked and open the server list, replacing the dialog so Escape on
    /// the list returns to the title.
    ProceedMultiplayer(bool),
    Pop,
    Quit,
    /// Keep the staged Video Settings and stay on the page.
    Apply,
    /// Keep the staged Video Settings and close the page.
    Done,
    Tab(usize),
    GuiScale(i32),
    MaxFps(i32),
    Vsync(bool),
    /// FOV slider on the Options screen: applies immediately, like vanilla.
    OptionsFov(i32),
    /// Sound category volume, `0.0..=1.0`. The category is its
    /// `Category::index`, so the order is the vanilla one.
    SoundVolume(usize, f32),
    /// Cycle the output device of the Music & Sounds page.
    SoundDeviceNext,
    /// Closed captions (`options.showSubtitles`): subtitles for played
    /// sounds when on.
    ToggleSubtitles,
    /// `options.hideSplashTexts`: no splash on the title screen.
    ToggleHideSplash,
    /// `options.darkMojangStudiosBackgroundColor`: the logo in greys.
    ToggleMonochromeLogo,
    /// HRTF-based directional audio when on.
    ToggleDirectionalAudio,
    /// `options.music_frequency`: Default, Frequent, Constant.
    CycleMusicFrequency,
    /// `options.musicToast`: Never, Pause Menu, Pause Menu and Toast.
    CycleMusicToast,
    /// Panorama Scroll Speed, vanilla's `0.0..=1.0` multiplier in 1 % steps;
    /// 1.0 is 100 % and the default.
    PanoramaSpeed(f32),
    /// Video Settings' "Debug": the `--debug` overlay on or off.
    ToggleDebug,
    MenuBlur(i32),
    /// Chat delay in seconds, 0.0..=6.0 in 0.1 s steps.
    ChatDelay(f32),
    /// Notification display time multiplier, 0.5..=10.0 in 0.1x steps.
    NotificationTime(f32),
    /// Accessibility "High Contrast": apply or remove the built-in pack.
    HighContrast(bool),
    Backend(BackendKind),
    Language(usize),
    /// Apply an installed resource pack at the top of the stack.
    PackEnable(String),
    /// Remove a pack from the applied stack.
    PackDisable(String),
    /// Move an applied pack up (true) or down the priority stack.
    PackMove(String, bool),
    /// Open the packs folder in the platform file manager.
    OpenPackFolder,
    Scroll(i32),
    /// Translation key of a non-screen control (an accessibility setting or
    /// link) that has no behavior yet. Screen entries use `MissingScreen`
    /// instead so they open a visible page.
    Placeholder(&'static str),
    /// Open the placeholder page for an existing but unimplemented menu.
    MissingScreen(&'static str),
    /// MCRender page tab.
    McTab(usize),
    /// Make an account the one a launch would use, renewing its session when
    /// the Microsoft token has expired.
    McPlayAccount(usize),
    /// Move an account up (true) or down the list.
    McMoveAccount(usize, bool),
    /// Delete the account on this row.
    McRemoveAccountAt(usize),
    McAddAccount,
    /// The offline/Microsoft choice in the account chooser.
    McChooseOffline,
    McChooseMicrosoft,
    /// Create the offline account named in the username field.
    McCreateOffline,
    /// Back out of the chooser or one of its forms.
    McAuthBack,
    McOpenBrowser,
    /// Re-download the vanilla asset set from Mojang.
    McRedownload,
}

pub struct LanguageState {
    /// `AbstractScrollArea.scrollAmount`: a double, so dragging the scrollbar
    /// moves the list a pixel at a time instead of in whole rows.
    pub scroll: f64,
    /// `AbstractScrollArea.scrolling`: the scrollbar thumb is being dragged.
    pub scrolling: bool,
    /// Pointer position of the previous drag event, so a drag knows its delta.
    pub drag_y: f64,
    /// Set once the list has been centred on the current language, so a user
    /// who scrolls back to the very top stays there.
    pub recentred: bool,
    /// `gui.language.search`: the box filters the list as it is typed, like
    /// `LanguageSelectScreen`'s responder. The caret always sits at the end.
    pub search: String,
    /// `AbstractSelectionList.isFocused`: selected and focused are different
    /// things. Clicking a row focuses the list and its border turns white;
    /// clicking the search box or a button takes that focus away and the
    /// border goes grey again.
    pub list_focused: bool,
}

impl Default for LanguageState {
    fn default() -> Self {
        Self {
            scroll: 0.0,
            scrolling: false,
            drag_y: 0.0,
            recentred: false,
            search: String::new(),
            list_focused: false,
        }
    }
}

/// `OptionsList` scroll of the Music & Sounds page. Vanilla scrolls it like
/// any options page; eight 25 px rows need 220 px and a 427x240 GUI (the
/// default window at scale 2) only shows 172 of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundState {
    pub scroll: i32,
}

/// 26.3 draws the menu panorama at 75 % brightness under every non-title
/// screen (`Screen.renderBackground`'s 0.25 darkness); the title screen is the
/// only page that shows it at full strength. Measured against a live capture:
/// vanilla = this renderer x 0.75 on every panorama pixel of the Options page.
const SCREEN_PANORAMA_ALPHA: f32 = 0.75;

/// The darkening tile the applied stack overrides, if any: vanilla's own is
/// black at 25 %, High Contrast's is opaque black, Programmer Art's is dirt.
const MENU_BACKGROUND: &str = "textures/gui/menu_background.png";

/// Whether a pack above the default one replaces `menu_background`. The page
/// then has to blit that tile instead of just dimming the panorama, which is
/// exactly the same thing for vanilla's black tile and the whole point for
/// High Contrast's black or Programmer Art's dirt.
pub(crate) fn pack_menu_background(assets: &Assets) -> bool {
    assets.textures.has_override(MENU_BACKGROUND)
}

/// Vanilla's non-title menus draw the rotating panorama and then the
/// `menu_background` darkening layer on top. The app blurs the cubemap once in
/// the background, so this is one full-resolution GPU panorama draw per frame
/// either way.
pub(crate) fn draw_background(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    panorama: &Panorama,
    fov_degrees: f32,
    blurred: Option<&Arc<PanoramaFaces>>,
    blur: i32,
) {
    if pack_menu_background(assets) {
        draw_panorama(painter, panorama, fov_degrees, blurred, blur, 1.0);
        draw_menu_background(painter, assets, ui);
    } else {
        draw_panorama(
            painter,
            panorama,
            fov_degrees,
            blurred,
            blur,
            SCREEN_PANORAMA_ALPHA,
        );
    }
}

/// `Screen.renderBackground`'s darkening layer: `gui/menu_background` is a
/// 16x16 tile blitted on a 32 px grid over the panorama. Vanilla's tile is
/// black at 25 %, which reads as "the panorama at 75 %", but the pack decides
/// the art: High Contrast replaces it with opaque black and Programmer Art
/// with dirt, so the whole backdrop follows the applied stack instead of a
/// hardcoded alpha.
pub(crate) fn draw_menu_background(painter: &mut Painter, assets: &Assets, ui: Ui) {
    draw_menu_background_clipped(
        painter,
        assets,
        ui,
        Rect::new(0, 0, ui.width, ui.height),
    );
}

/// The same layer over part of the screen (Create World keeps its tab strip
/// undimmed), clipped so the 32 px grid still starts at the screen's origin.
pub(crate) fn draw_menu_background_clipped(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    clip: Rect,
) {
    if clip.w <= 0 || clip.h <= 0 {
        return;
    }
    let tile = 32.0;
    let tiles_x = (ui.width as f32 / tile).ceil();
    let tiles_y = (ui.height as f32 / tile).ceil();
    painter.push_clip(clip);
    painter.rect(
        &assets.menu_background,
        Rect::new(0, 0, ui.width, ui.height),
        [
            0.0,
            0.0,
            tiles_x * assets.menu_background.width as f32,
            tiles_y * assets.menu_background.height as f32,
        ],
        WHITE,
        Filter::Nearest,
    );
    painter.pop_clip();
}

/// The same panorama at an explicit brightness, for the pages that draw part
/// of the screen undimmed (Create World's tab strip) and darken the rest
/// themselves.
pub(crate) fn draw_panorama(
    painter: &mut Painter,
    panorama: &Panorama,
    fov_degrees: f32,
    blurred: Option<&Arc<PanoramaFaces>>,
    blur: i32,
    brightness: f32,
) {
    let faces = if blur > 2 {
        blurred.cloned().unwrap_or_else(|| panorama.faces.clone())
    } else {
        panorama.faces.clone()
    };
    painter.panorama(faces, panorama.yaw_degrees, brightness, fov_degrees);
}

/// A submenu's section: `menu_list_background` is a plain wash (black at
/// 44 % in vanilla, opaque black in High Contrast) bounded by the two 2 px
/// separators. Vanilla blits it declaring a 32x32 texture, so the 16x16 art
/// stretches 2x and repeats every 32 px; stretching a single tile over the
/// whole section turns Programmer Art's dirt list background into one giant
/// patch.
fn draw_section(painter: &mut Painter, assets: &Assets, ui: Ui) {
    draw_section_from(
        painter,
        assets,
        ui,
        SUB_HEADER - 2,
        ui.height - SUB_FOOTER,
        true,
    );
}

/// A `MenuTabBar` page's chrome, shared by Create New World, Video Settings and
/// the MCRender page: the header separator runs from both screen edges up to the
/// tab strip's sides (its selected tab opens into the page, so it gets no line),
/// and the footer line sits two pixels above the 33 px footer. Like Create New
/// World, the page itself is the dimmed panorama — `tab_selected.png` has a
/// transparent middle, so an extra section wash would make the open tab lighter
/// than the page it belongs to.
pub(crate) fn draw_tabbed_page_chrome(painter: &mut Painter, assets: &Assets, ui: Ui, bar: Rect) {
    // 26.3 `MenuTabBar` draws the separator at the bar's bottom edge (two pixels
    // above the tab bottom edge), split around the bar.
    let line = bar.y + bar.h - 2;
    for (x, width) in separator_segments(ui, Some(bar)) {
        if width > 0 {
            painter.rect(
                &assets.header_separator,
                Rect::new(x, line, width, 2),
                [0.0, 0.0, 32.0, 2.0],
                WHITE,
                Filter::Nearest,
            );
        }
    }
    let footer = (ui.height - SUB_FOOTER - 2).max(bar.y + bar.h);
    painter.rect(
        &assets.footer_separator,
        Rect::new(0, footer, ui.width, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
}

/// The header separator's two segments around a tab bar: `MenuTabBar` blits one
/// strip from the left edge to the first tab and another from the last tab's
/// right edge to the screen edge, so the line never crosses the tabs. Pages
/// without tabs get the whole width in the first segment.
pub(crate) fn separator_segments(ui: Ui, bar: Option<Rect>) -> [(i32, i32); 2] {
    let Some(bar) = bar else {
        return [(0, ui.width), (0, 0)];
    };
    let left = bar.x.clamp(0, ui.width);
    let right = (bar.x + bar.w).clamp(0, ui.width);
    [(0, left), (right, (ui.width - right).max(0))]
}

/// The section wash and its two separator lines, for a page whose header ends
/// at `top` (the separator's y) and whose footer starts at `footer`.
fn draw_section_from(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    top: i32,
    footer: i32,
    header: bool,
) {
    let height = (footer + 2 - top).max(0);
    if height > 0 {
        let tile = 32.0;
        let tiles_x = (ui.width as f32 / tile).ceil();
        let tiles_y = (height as f32 / tile).ceil();
        painter.rect(
            &assets.menu_list_background,
            Rect::new(0, top, ui.width, height),
            [
                0.0,
                0.0,
                tiles_x * assets.menu_list_background.width as f32,
                tiles_y * assets.menu_list_background.height as f32,
            ],
            WHITE,
            Filter::Nearest,
        );
    }
    if header {
        painter.rect(
            &assets.header_separator,
            Rect::new(0, top, ui.width, 2),
            [0.0, 0.0, 32.0, 2.0],
            WHITE,
            Filter::Nearest,
        );
    }
    painter.rect(
        &assets.footer_separator,
        Rect::new(0, footer, ui.width, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
}

/// Pages without tabs, whose section starts under the title.
pub(crate) fn draw_submenu_chrome(painter: &mut Painter, assets: &Assets, ui: Ui) {
    draw_section(painter, assets, ui);
}

/// 26.3 `MenuTabBar.arrangeElements`: the tabs are `min(400, width) - 28` wide,
/// centred, 24 px tall, and each one is rounded to an even width. Returns the
/// whole bar's rectangle and one tab's width.
pub(crate) fn tab_bar(ui: Ui, count: usize, y: i32) -> (Rect, i32) {
    if count == 0 {
        return (Rect::new(0, y, 0, 24), 0);
    }
    let usable = (ui.width.min(400) - 28).max(count as i32 * 2);
    let width = (usable / count as i32 / 2) * 2;
    let total = width * count as i32;
    // Vanilla centres the row with a fractional x; this renderer rounds the
    // pair to even pixels, so the row lands one pixel left of the capture
    // unless it is nudged right.
    let x = ((ui.width - total) / 2 / 2) * 2 + 2;
    (Rect::new(x, y, total, 24), width)
}

/// The `index`-th tab of a `count`-tab `MenuTabBar` at `y`.
pub(crate) fn tab_rect(ui: Ui, index: usize, count: usize, y: i32) -> Rect {
    let (bar, width) = tab_bar(ui, count, y);
    Rect::new(bar.x + index as i32 * width, bar.y, width, bar.h)
}

/// The tab row's rectangle from its first and last tab.
pub(crate) fn tab_bar_of(widgets: &Widgets, base: u32, count: usize) -> Option<Rect> {
    let first = widgets.rect_of(base)?;
    let last = widgets.rect_of(base + count as u32 - 1)?;
    Some(Rect::new(first.x, first.y, last.x + last.w - first.x, first.h))
}

/// A list's section, at the list's measured bounds: `top` and `bottom` are
/// the content edges vanilla passes to `AbstractSelectionList`, so the wash and
/// both separators extend 2 px past them. The header line covers the list's
/// first 2 px, exactly like the options pages.
pub(crate) fn draw_list_chrome(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    top: i32,
    bottom: i32,
) {
    let wash_top = top - 2;
    let height = (bottom + 2 - wash_top).max(0);
    if height > 0 {
        let tile = 32.0;
        let tiles_x = (ui.width as f32 / tile).ceil();
        let tiles_y = (height as f32 / tile).ceil();
        painter.rect(
            &assets.menu_list_background,
            Rect::new(0, wash_top, ui.width, height),
            [
                0.0,
                0.0,
                tiles_x * assets.menu_list_background.width as f32,
                tiles_y * assets.menu_list_background.height as f32,
            ],
            WHITE,
            Filter::Nearest,
        );
    }
    painter.rect(
        &assets.header_separator,
        Rect::new(0, wash_top, ui.width, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
    painter.rect(
        &assets.footer_separator,
        Rect::new(0, bottom, ui.width, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
}

/// One `AbstractSelectionList`'s own chrome: the `menu_list_background` wash
/// over exactly that rectangle (tiled 32 px like vanilla's `blit(..., 32, 32)`)
/// plus the two separator strips, blitted at `y - 2` and at the list's bottom
/// edge. Pages that are not a full-width `OptionsList` (the language and
/// resource-pack lists) draw this per list instead of the full-width section.
pub(crate) fn draw_list_background(painter: &mut Painter, assets: &Assets, rect: Rect) {
    if rect.w > 0 && rect.h > 0 {
        let tile = 32.0;
        let tiles_x = (rect.w as f32 / tile).ceil();
        let tiles_y = (rect.h as f32 / tile).ceil();
        painter.rect(
            &assets.menu_list_background,
            rect,
            [
                0.0,
                0.0,
                tiles_x * assets.menu_list_background.width as f32,
                tiles_y * assets.menu_list_background.height as f32,
            ],
            WHITE,
            Filter::Nearest,
        );
    }
    painter.rect(
        &assets.header_separator,
        Rect::new(rect.x, rect.y - 2, rect.w, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
    painter.rect(
        &assets.footer_separator,
        Rect::new(rect.x, rect.y + rect.h, rect.w, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
}

// ---------------------------------------------------------------------------
// Music & Sound Options
// ---------------------------------------------------------------------------

/// Ids of the eleven category sliders: `SOUND_BASE + Category::index`.
const SOUND_BASE: u32 = 300;
/// The last slider is `SOUND_BASE + Category::Ui.index()`. Below the grid
/// are the Device cycle and the four toggles/cycles.
const SOUND_LAST_SLIDER: u32 = SOUND_BASE + 10;
const SOUND_DEVICE_ID: u32 = SOUND_BASE + 11;
const SOUND_SUBTITLES_ID: u32 = SOUND_BASE + 12;
const SOUND_DIRECTIONAL_ID: u32 = SOUND_BASE + 13;
const SOUND_FREQUENCY_ID: u32 = SOUND_BASE + 14;
const SOUND_TOAST_ID: u32 = SOUND_BASE + 15;
/// `OptionsList` rows are 25 px apart, like the other options pages.
const SOUND_ROW: i32 = 25;
/// `OptionsList` width for a `BIG_BUTTON_WIDTH` row: the whole section.
const SOUND_MASTER_WIDTH: i32 = 310;
/// `SoundOptionsScreen.addOptions`, from the top of the Master row: Master
/// Volume (`addBig`), the ten other `SoundSource`s (`addSmall`, two per
/// row), the Device cycle (`addBig`), Closed Captions | Directional Audio
/// and Music Frequency | Music Toast.
const SOUND_GRID_OFFSET: i32 = SOUND_ROW;
const SOUND_DEVICE_OFFSET: i32 = SOUND_GRID_OFFSET + 5 * SOUND_ROW;
const SOUND_TOGGLE_OFFSET: i32 = SOUND_DEVICE_OFFSET + SOUND_ROW;
const SOUND_FREQUENCY_OFFSET: i32 = SOUND_TOGGLE_OFFSET + SOUND_ROW;
/// Bottom of the eight rows, measured from the top of the Master row.
const SOUND_CONTENT_HEIGHT: i32 = SOUND_FREQUENCY_OFFSET + 20;
/// `OptionsSubScreen` keeps `OptionsList` above its 32 px footer.
const SOUND_LIST_BOTTOM: i32 = 33;
/// `AbstractSelectionList` draws a 6 px scrollbar inside the list's right
/// edge when the content is taller than the list.
const SOUND_SCROLLBAR_WIDTH: i32 = 6;

/// Vanilla's slider caption: `options.percent_value` ("%s: %s%%"), or
/// `options.off` at exactly 0. `percentValue` truncates, so 0.999 is 99%.
fn volume_label(assets: &Assets, category: crate::audio::Category, value: f32) -> String {
    let caption = assets.text(category.text_key());
    if value <= 0.0 {
        format!("{caption}: {}", assets.text("options.off"))
    } else {
        assets.text_args(
            "options.percent_value",
            &[&caption, &format!("{}", (value * 100.0).floor() as i32)],
        )
    }
}

/// Value of the Device cycle button. Empty is vanilla's
/// `options.audioDevice.default` ("System Default"); OpenAL Soft's
/// "OpenAL Soft on " prefix is hidden, as in vanilla's label.
fn device_value(assets: &Assets, device: &str) -> String {
    if device.is_empty() {
        assets.text("options.audioDevice.default")
    } else {
        match device.strip_prefix(crate::audio::openal::OPENAL_SOFT_PREFIX) {
            Some(name) => name.to_owned(),
            None => device.to_owned(),
        }
    }
}

/// `options.generic_value` ("%s: %s") with `options.on`/`options.off`.
fn toggle_label(assets: &Assets, key: &str, value: bool) -> String {
    let value = if value {
        assets.text("options.on")
    } else {
        assets.text("options.off")
    };
    format!("{}: {value}", assets.text(key))
}

/// `OptionsSubScreen` Done button, in the 33 px footer. The default footer is
/// a single 200 px `gui.done`; only the pages that add their own pair use
/// 150 px buttons.
fn sound_done(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 - 100, ui.height - 26, 200, 20)
}

/// `OptionsList` starts its first row four pixels below the section's top edge
/// (`y = 33 + 4`), one pixel lower than the 36 px header of the other pages.
const SOUND_CONTENT_TOP: i32 = 37;

/// How far the eight rows overflow the list, 0 when they all fit.
fn sound_max_scroll(ui: Ui) -> i32 {
    let visible = (ui.height - SOUND_LIST_BOTTOM - SOUND_CONTENT_TOP).max(0);
    (SOUND_CONTENT_HEIGHT - visible).max(0)
}

/// Mouse wheel on the page: vanilla scrolls an `OptionsList` half a row per
/// notch (`AbstractSelectionList.mouseScrolled`).
pub fn scroll_sound(ui: Ui, state: &mut SoundState, direction: f32) {
    let step = (SOUND_ROW / 2).max(1);
    state.scroll = (state.scroll - direction.signum() as i32 * step)
        .clamp(0, sound_max_scroll(ui));
}

/// `AbstractSelectionList.render`'s scrollbar, drawn only when the list
/// overflows.
fn draw_sound_scrollbar(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &SoundState,
) {
    let max = sound_max_scroll(ui);
    if max <= 0 {
        return;
    }
    let area = Rect::new(
        ui.width / 2 - SOUND_MASTER_WIDTH / 2,
        SOUND_CONTENT_TOP,
        SOUND_MASTER_WIDTH,
        (ui.height - SOUND_LIST_BOTTOM - SOUND_CONTENT_TOP).max(0),
    );
    let track = Rect::new(
        area.x + area.w - SOUND_SCROLLBAR_WIDTH,
        area.y,
        SOUND_SCROLLBAR_WIDTH,
        area.h,
    );
    painter.fill(&assets.white, track, 0xFF00_0000);
    // Vanilla's thumb is `height * height / maxScroll`, clamped to 32 px
    // and to eight pixels less than the list height.
    let thumb_height = (area.h * area.h / max).clamp(32, (area.h - 8).max(32));
    let travel = (area.h - thumb_height).max(0);
    let scroll = state.scroll.clamp(0, max);
    let thumb_y = area.y + scroll * travel / max;
    let thumb = Rect::new(track.x, thumb_y, SOUND_SCROLLBAR_WIDTH, thumb_height);
    let hovered = thumb.contains(mouse.0, mouse.1);
    painter.fill(
        &assets.white,
        thumb,
        if hovered { 0xFFC0_C0C0 } else { 0xFF80_8080 },
    );
}

pub fn sound_widgets(assets: &Assets, ui: Ui, settings: &Settings, state: &SoundState) -> Widgets {
    use crate::audio::Category;

    let mut widgets = Widgets::new();
    let volumes = settings.sound_volumes;
    // `AbstractSelectionList` clamps the scroll when the window is resized.
    let scroll = state.scroll.clamp(0, sound_max_scroll(ui));
    let top = SOUND_CONTENT_TOP - scroll;
    // `SoundOptionsScreen` puts Master Volume in its own big row, then the
    // other ten `SoundSource`s two per row in enum order.
    widgets.slider(
        Rect::new(
            ui.width / 2 - SOUND_MASTER_WIDTH / 2,
            top,
            SOUND_MASTER_WIDTH,
            20,
        ),
        volume_label(assets, Category::Master, volumes[Category::Master.index()]),
        volumes[Category::Master.index()],
        SOUND_BASE,
    );
    for category in Category::ALL.iter().skip(1) {
        let index = category.index() - 1;
        let x = if index % 2 == 0 {
            ui.width / 2 - 155
        } else {
            ui.width / 2 + 5
        };
        let y = top + SOUND_GRID_OFFSET + (index as i32 / 2) * SOUND_ROW;
        let value = volumes[category.index()];
        widgets.slider(
            Rect::new(x, y, 150, 20),
            volume_label(assets, *category, value),
            value,
            SOUND_BASE + category.index() as u32,
        );
    }
    // The Device cycle is another full-width row, like Master Volume.
    widgets.cycle(
        Rect::new(
            ui.width / 2 - SOUND_MASTER_WIDTH / 2,
            top + SOUND_DEVICE_OFFSET,
            SOUND_MASTER_WIDTH,
            20,
        ),
        assets.text("options.audioDevice"),
        device_value(assets, &settings.sound_device),
        SOUND_DEVICE_ID,
    );
    widgets.button(
        at(left_column(ui), top + SOUND_TOGGLE_OFFSET),
        toggle_label(assets, "options.showSubtitles", settings.subtitles),
        SOUND_SUBTITLES_ID,
    );
    widgets.button(
        at(right_column(ui), top + SOUND_TOGGLE_OFFSET),
        toggle_label(assets, "options.directionalAudio", settings.directional_audio),
        SOUND_DIRECTIONAL_ID,
    );
    widgets.cycle(
        at(left_column(ui), top + SOUND_FREQUENCY_OFFSET),
        assets.text("options.music_frequency"),
        assets.text(settings.music_frequency.key()),
        SOUND_FREQUENCY_ID,
    );
    widgets.cycle(
        at(right_column(ui), top + SOUND_FREQUENCY_OFFSET),
        assets.text("options.musicToast"),
        assets.text(settings.music_toast.key()),
        SOUND_TOAST_ID,
    );
    // The strings come from the language files, so a pack can retranslate a
    // row; a row nothing translates carries no tooltip at all.
    if let Some(text) = option_tooltip(assets, "options.showSubtitles") {
        widgets.tooltip(SOUND_SUBTITLES_ID, text);
    }
    let directional = if settings.directional_audio {
        "options.directionalAudio.on.tooltip"
    } else {
        "options.directionalAudio.off.tooltip"
    };
    if let Some(text) = assets.tooltip(directional) {
        widgets.tooltip(SOUND_DIRECTIONAL_ID, text);
    }
    if let Some(text) = option_tooltip(assets, "options.music_frequency") {
        widgets.tooltip(SOUND_FREQUENCY_ID, text);
    }
    if let Some(text) = assets.tooltip(&format!("{}.tooltip", settings.music_toast.key())) {
        widgets.tooltip(SOUND_TOAST_ID, text);
    }
    widgets.button(sound_done(ui), assets.text("gui.done"), DONE_ID);
    widgets
}

pub fn render_sound(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    panorama: &Panorama,
    background: Option<&Arc<PanoramaFaces>>,
    state: &SoundState,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        crate::gui::panorama::DEFAULT_FOV_DEGREES,
        background,
        settings.menu_blur * 10,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    // `HeaderAndFooterLayout` centres the 9 px title in the 33 px header.
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.sounds.title"),
        ui.width / 2,
        SUB_TITLE_Y + 1,
        WHITE,
        true,
    );
    // `OptionsList` clips its rows between the header and the 33 px footer.
    let list = Rect::new(
        0,
        SOUND_CONTENT_TOP - 4,
        ui.width,
        (ui.height - SOUND_LIST_BOTTOM - (SOUND_CONTENT_TOP - 4)).max(0),
    );
    let widgets = sound_widgets(assets, ui, settings, state);
    widgets.render_clipped(
        &mut painter,
        assets,
        mouse,
        focused,
        Some(list),
    );
    // Done is part of the footer, not of the scrolling list.
    let done = sound_done(ui);
    crate::gui::widget::button(
        &mut painter,
        assets,
        done,
        &assets.text("gui.done"),
        crate::gui::widget::state_for(done, mouse, focused == Some(DONE_ID)),
    );
    draw_sound_scrollbar(&mut painter, assets, ui, mouse, state);
    widgets.render_tooltip(&mut painter, assets, mouse, ui);
}

pub fn click_sound(
    assets: &Assets,
    ui: Ui,
    settings: &Settings,
    mouse: (i32, i32),
    focus: &mut Option<u32>,
    state: &SoundState,
) -> Action {
    // `AbstractSelectionList` only accepts clicks inside its rectangle; the
    // footer's Done stays reachable outside the scrolling list.
    let list = Rect::new(
        0,
        SOUND_CONTENT_TOP - 4,
        ui.width,
        (ui.height - SOUND_LIST_BOTTOM - (SOUND_CONTENT_TOP - 4)).max(0),
    );
    if !list.contains(mouse.0, mouse.1) {
        if sound_done(ui).contains(mouse.0, mouse.1) {
            *focus = Some(DONE_ID);
            return Action::Pop;
        }
        return Action::None;
    }
    match sound_widgets(assets, ui, settings, state).hit(mouse) {
        Some(Hit::Slider(id, value)) if (SOUND_BASE..=SOUND_LAST_SLIDER).contains(&id) => {
            *focus = Some(id);
            Action::SoundVolume((id - SOUND_BASE) as usize, value)
        }
        // Sliders are silent, like the page's own sliders in vanilla.
        Some(Hit::Slider(id, _)) => {
            *focus = Some(id);
            Action::None
        }
        Some(Hit::Click(id)) if (SOUND_BASE..=SOUND_LAST_SLIDER).contains(&id) => {
            *focus = Some(id);
            Action::None
        }
        Some(Hit::Click(id)) => {
            *focus = Some(id);
            match id {
                SOUND_DEVICE_ID => Action::SoundDeviceNext,
                SOUND_SUBTITLES_ID => Action::ToggleSubtitles,
                SOUND_DIRECTIONAL_ID => Action::ToggleDirectionalAudio,
                SOUND_FREQUENCY_ID => Action::CycleMusicFrequency,
                SOUND_TOAST_ID => Action::CycleMusicToast,
                DONE_ID => Action::Pop,
                _ => Action::None,
            }
        }
        None => Action::None,
    }
}

fn left_column(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 - 155, 0, 150, 20)
}

fn right_column(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 + 5, 0, 150, 20)
}

/// 26.3's Options grid rounds its two columns one pixel inwards of the sub-page
/// columns: on an 821 px GUI the cells are at 256 and 414 (centre-154 and
/// centre+4), an 8 px gap instead of the sub-pages' 10 px.
fn options_left_column(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 - 154, 0, 150, 20)
}

fn options_right_column(ui: Ui) -> Rect {
    Rect::new(ui.width / 2 + 4, 0, 150, 20)
}

fn at(mut rect: Rect, y: i32) -> Rect {
    rect.y = y;
    rect
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// 26.3 top-aligns the page instead of centring it on `height / 6 - 12`: the
/// title sits at 12, the FOV/Online row at 29 (measured on the 1498x894 GUI
/// capture), and `Done` is 26 px above the bottom edge.
fn options_top(_ui: Ui) -> i32 {
    OPTIONS_TOP
}

/// The FOV/Online row is followed by a 42 px spacer, then the 5x2 grid.
fn options_grid_top(_ui: Ui) -> i32 {
    OPTIONS_GRID_TOP
}

const OPTIONS_TOP: i32 = 29;
const OPTIONS_GRID_TOP: i32 = 91;

/// Vanilla's FOV value text: 70 is "Normal" and 110 is "Quake Pro"; every
/// other value is printed as a number.
fn fov_value_label(assets: &Assets, fov: i32) -> String {
    match fov {
        70 => assets.text("options.fov.min"),
        110 => assets.text("options.fov.max"),
        other => other.to_string(),
    }
}

pub fn options_widgets(assets: &Assets, ui: Ui, settings: &Settings) -> Widgets {
    let mut widgets = Widgets::new();
    let top = options_top(ui);
    let fov = (settings.fov - FOV_MIN) as f32 / (FOV_MAX - FOV_MIN) as f32;
    widgets.slider(
        at(options_left_column(ui), top),
        format!(
            "{}: {}",
            assets.text("options.fov"),
            fov_value_label(assets, settings.fov)
        ),
        fov.clamp(0.0, 1.0),
        FOV_ID,
    );
    widgets.button(
        at(options_right_column(ui), top),
        assets.text("options.online"),
        ONLINE_ID,
    );
    for (index, key) in OPTIONS_ENTRIES.iter().enumerate() {
        let column = if index % 2 == 0 {
            options_left_column(ui)
        } else {
            options_right_column(ui)
        };
        let y = options_grid_top(ui) + (index as i32 / 2) * OPTION_SPACING;
        widgets.button(at(column, y), assets.text(key), index as u32);
    }
    widgets.button(
        Rect::new(ui.width / 2 - 100, ui.height - 26, 200, 20),
        assets.text("gui.done"),
        DONE_ID,
    );
    widgets
}

pub fn render_options(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    panorama: &Panorama,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        crate::gui::panorama::DEFAULT_FOV_DEGREES,
        background,
        settings.menu_blur * 10,
    );
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.title"),
        ui.width / 2,
        12,
        WHITE,
        true,
    );
    options_widgets(assets, ui, settings).render(&mut painter, assets, mouse, focused);
}

pub fn click_options(
    assets: &Assets,
    ui: Ui,
    settings: &Settings,
    mouse: (i32, i32),
    focus: &mut Option<u32>,
) -> Action {
    match options_widgets(assets, ui, settings).hit(mouse) {
        Some(Hit::Slider(FOV_ID, value)) => {
            *focus = Some(FOV_ID);
            Action::OptionsFov(
                (FOV_MIN as f32 + value * (FOV_MAX - FOV_MIN) as f32).round() as i32,
            )
        }
        Some(Hit::Click(id)) => {
            *focus = Some(id);
            match id {
                ONLINE_ID => Action::MissingScreen("options.online"),
                // Music & Sounds is the second grid cell, beside Skin
                // Customization, exactly like 1.20.1.
                1 => Action::Push(ScreenId::Sound),
                2 => Action::Push(ScreenId::Video),
                4 => Action::Push(ScreenId::Language),
                6 => Action::Push(ScreenId::ResourcePack),
                7 => Action::Push(ScreenId::Accessibility),
                // The last row is MCRender... | Credits & Attribution..., in
                // the cells 26.3 draws Telemetry Data and Credits in.
                8 => Action::Push(ScreenId::McRender),
                DONE_ID => Action::Pop,
                id if (id as usize) < OPTIONS_ENTRIES.len() => {
                    Action::MissingScreen(OPTIONS_ENTRIES[id as usize])
                }
                _ => Action::None,
            }
        }
        // Clicking empty space keeps the last-used widget highlighted, as
        // requested; vanilla-style focus only moves when another widget is
        // used or Tab is pressed.
        _ => Action::None,
    }
}

// ---------------------------------------------------------------------------
// Not implemented
// ---------------------------------------------------------------------------

/// A screen that exists in vanilla but has no renderer implementation here.
/// Showing this page is better than silently logging the click: the user gets
/// the real screen title, a clear explanation and a way back.
pub fn missing_widgets(ui: Ui) -> Widgets {
    let mut widgets = Widgets::new();
    widgets.button(
        Rect::new(ui.width / 2 - SUB_DONE_WIDTH / 2, ui.height - 26, SUB_DONE_WIDTH, 20),
        "Done",
        DONE_ID,
    );
    widgets
}

pub fn render_missing(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    title: &str,
    body: &str,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        fov_degrees,
        background,
        blur,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        title,
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    assets.font.draw_centered(
        &mut painter,
        body,
        ui.width / 2,
        ui.height / 2 - 20,
        0xFFA0A0A0,
        true,
    );
    missing_widgets(ui).render(&mut painter, assets, mouse, focused);
}

pub fn click_missing(ui: Ui, mouse: (i32, i32), focus: &mut Option<u32>) -> Action {
    match missing_widgets(ui).hit(mouse) {
        Some(Hit::Click(DONE_ID)) => {
            *focus = Some(DONE_ID);
            Action::Pop
        }
        _ => Action::None,
    }
}

// ---------------------------------------------------------------------------
// Video settings (custom tabbed page)
// ---------------------------------------------------------------------------

pub const VIDEO_TABS: [&str; 2] = ["General", "Graphics"];

fn panel(ui: Ui, row: i32) -> Rect {
    Rect::new(
        ui.width / 2 - PANEL_WIDTH / 2,
        VIDEO_TOP + row * ROW_HEIGHT,
        PANEL_WIDTH,
        20,
    )
}


fn gui_scale_value(assets: &Assets, settings: &Settings) -> String {
    if settings.gui_scale <= 0 {
        assets.text("options.guiScale.auto")
    } else {
        // The stored value is the user's preference. The effective scale is
        // clamped when the UI is built, never by rewriting the setting, so a
        // window that has not been resized yet cannot downgrade the choice.
        settings.gui_scale.to_string()
    }
}

fn backend_value(settings: &Settings) -> String {
    settings.backend_kind().label().to_owned()
}

/// Next backend in the visible cycle; disabled and unknown current values fall
/// back to Auto.
fn next_backend(settings: &Settings) -> BackendKind {
    let choices = BackendKind::visible_choices(&settings.disabled_backends);
    let current = settings.backend_kind();
    match choices.iter().position(|kind| *kind == current) {
        Some(index) => choices[(index + 1) % choices.len()],
        None => choices[0],
    }
}

fn framerate_label(assets: &Assets, settings: &Settings) -> String {
    let value = if settings.max_fps >= MAX_FPS_UNLIMITED {
        assets.text("options.framerateLimit.max")
    } else {
        assets.text_args("options.framerate", &[&settings.max_fps.to_string()])
    };
    format!("{}: {value}", assets.text("options.framerateLimit"))
}

pub fn video_widgets(assets: &Assets, ui: Ui, settings: &Settings, tab: usize) -> Widgets {
    let mut widgets = Widgets::new();

    // The tab row is flush against the top of the screen, exactly where the
    // Create New World tabs are.
    for (index, label) in VIDEO_TABS.iter().enumerate() {
        widgets.tab(
            tab_rect(ui, index, VIDEO_TABS.len(), 0),
            *label,
            TAB_BASE + index as u32,
            index == tab,
        );
    }

    match tab {
        0 => {
            // Two half-width columns on the same 25 px row pitch as the other
            // menus: GUI Scale | Max Framerate, then VSync | Debug.
            let top = VIDEO_TOP;
            let row = top + ROW_HEIGHT;
            widgets.cycle(
                at(left_column(ui), top),
                assets.text("options.guiScale"),
                gui_scale_value(assets, settings),
                0,
            );
            let fps_value = (settings.max_fps.clamp(10, MAX_FPS_UNLIMITED) - 10) as f32 / 250.0;
            widgets.slider(
                at(right_column(ui), top),
                framerate_label(assets, settings),
                fps_value,
                1,
            );
            widgets.cycle(
                at(left_column(ui), row),
                assets.text("options.vsync"),
                settings.vsync_label(assets),
                2,
            );
            // It applies at once, like the frame chart it turns on.
            widgets.cycle(
                at(right_column(ui), row),
                "Debug",
                if settings.debug {
                    assets.text("options.on")
                } else {
                    assets.text("options.off")
                },
                DEBUG_ID,
            );
        }
        _ => {
            widgets.cycle(
                panel(ui, 0),
                assets.text("options.graphics"),
                backend_value(settings),
                20,
            );
        }
    }

    // Apply stays under the section, next to the other footer button, on the
    // same 150 px pair with an 8 px gap that Create New World uses.
    widgets.button(
        Rect::new(ui.width / 2 - 154, ui.height - 26, 150, 20),
        "Apply",
        APPLY_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 4, ui.height - 26, 150, 20),
        assets.text("gui.done"),
        DONE_ID,
    );
    // The Graphics tab's backend cycle is this renderer's graphics API choice.
    if let Some(text) = assets.tooltip("options.graphicsApi.tooltip") {
        widgets.tooltip(20, text);
    }
    widgets
}

pub fn render_video(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    tab: usize,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        fov_degrees,
        background,
        blur,
    );
    let widgets = video_widgets(assets, ui, settings, tab);
    // The same chrome and placement as the Create New World tabs: the tab row
    // names the page, so there is no separate title above it.
    if let Some(bar) = tab_bar_of(&widgets, TAB_BASE, VIDEO_TABS.len()) {
        draw_tabbed_page_chrome(&mut painter, assets, ui, bar);
    } else {
        draw_submenu_chrome(&mut painter, assets, ui);
    }
    widgets.render(&mut painter, assets, mouse, focused);
    widgets.render_tooltip(&mut painter, assets, mouse, ui);
}

fn fps_from_slider(value: f32) -> i32 {
    let steps = (value.clamp(0.0, 1.0) * 25.0).round() as i32;
    (10 + steps * 10).clamp(10, MAX_FPS_UNLIMITED)
}

/// Left/right-arrow stepping for the focused slider. Each control moves by the
/// increment it displays: 1 degree of FOV, 10 fps, 1 % of blur or of panorama
/// scroll speed, or 0.1x notification time. Placeholder sliders have no backing
/// state and deliberately return `None`.
pub fn adjust_slider(
    settings: &Settings,
    screen: ScreenId,
    id: u32,
    direction: i32,
    tab: usize,
) -> Action {
    match (screen, id) {
        (ScreenId::Options, FOV_ID) => {
            Action::OptionsFov((settings.fov + direction).clamp(FOV_MIN, FOV_MAX))
        }
        (ScreenId::Video, 1) if tab == 0 => {
            Action::MaxFps((settings.max_fps + direction * 10).clamp(10, MAX_FPS_UNLIMITED))
        }
        (ScreenId::Sound, SOUND_BASE..=SOUND_LAST_SLIDER) => {
            let index = (id - SOUND_BASE) as usize;
            let value = settings.sound_volumes[index] + direction as f32 * 0.01;
            Action::SoundVolume(index, crate::settings::round_hundredths(value, 0.0, 1.0))
        }
        (ScreenId::Accessibility, ACCESS_SPEED_ID) => {
            Action::PanoramaSpeed(crate::settings::round_hundredths(
                settings.panorama_speed + direction as f32 * 0.01,
                0.0,
                1.0,
            ))
        }
        (ScreenId::Accessibility, ACCESS_BLUR_ID) => {
            Action::MenuBlur((settings.menu_blur + direction).clamp(0, 10))
        }
        (ScreenId::Accessibility, ACCESS_NOTIFICATION_TIME_ID) => Action::NotificationTime(
            crate::settings::round_tenths(
                settings.notification_time + direction as f32 * 0.1,
                NOTIFICATION_TIME_MIN,
                NOTIFICATION_TIME_MAX,
            ),
        ),
        (ScreenId::Accessibility, ACCESS_CHAT_DELAY_ID) => Action::ChatDelay(
            crate::settings::round_tenths(
                settings.chat_delay + direction as f32 * 0.1,
                0.0,
                CHAT_DELAY_MAX,
            ),
        ),
        _ => Action::None,
    }
}

pub fn click_video(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    tab: usize,
    focus: &mut Option<u32>,
) -> Action {
    match video_widgets(assets, ui, settings, tab).hit(mouse) {
        Some(Hit::Click(id)) => {
            *focus = Some(id);
            match id {
                0 => {
                    let max = settings.max_gui_scale(
                        (ui.width * ui.scale) as u32,
                        (ui.height * ui.scale) as u32,
                    );
                    let current = settings.gui_scale.max(0);
                    Action::GuiScale(if current >= max { 0 } else { current + 1 })
                }
                2 => Action::Vsync(!settings.vsync),
                DEBUG_ID => Action::ToggleDebug,
                20 => Action::Backend(next_backend(settings)),
                APPLY_ID => Action::Apply,
                DONE_ID => Action::Done,
                id if (TAB_BASE..=TAB_BASE + 1).contains(&id) => {
                    Action::Tab((id - TAB_BASE) as usize)
                }
                _ => Action::None,
            }
        }
        Some(Hit::Slider(id, value)) => {
            *focus = Some(id);
            match id {
                1 => Action::MaxFps(fps_from_slider(value)),
                _ => Action::None,
            }
        }
        None => Action::None,
    }
}

/// Continue a slider drag from an x coordinate, even when the pointer has left
/// the widget's rectangle. Vanilla's `AbstractSliderButton.onDrag` maps the
/// cursor against the groove with no bounds check, so flicking the mouse fast
/// still reaches 0% or 100%.
pub fn drag_slider(
    assets: &Assets,
    ui: Ui,
    settings: &Settings,
    screen: ScreenId,
    id: u32,
    x: i32,
    tab: usize,
    sound: &SoundState,
) -> Action {
    let widgets = match screen {
        ScreenId::Options => options_widgets(assets, ui, settings),
        ScreenId::Sound => sound_widgets(assets, ui, settings, sound),
        ScreenId::Video => video_widgets(assets, ui, settings, tab),
        ScreenId::Accessibility => accessibility_widgets(assets, ui, settings),
        ScreenId::Language
        | ScreenId::ResourcePack
        | ScreenId::McRender
        | ScreenId::FirstAccount
        | ScreenId::Singleplayer
        | ScreenId::Multiplayer
        | ScreenId::MultiplayerWarning
        | ScreenId::CreateWorld
        | ScreenId::Customize
        | ScreenId::GameRules
        | ScreenId::Experiments
        | ScreenId::DataPacks
        | ScreenId::Presets
        | ScreenId::Missing => return Action::None,
    };
    let Some(rect) = widgets.rect_of(id) else {
        return Action::None;
    };
    let travel = (rect.w - 8).max(1) as f32;
    let value = ((x - rect.x - 4) as f32 / travel).clamp(0.0, 1.0);
    match (screen, id) {
        (ScreenId::Options, FOV_ID) => Action::OptionsFov(
            (FOV_MIN as f32 + value * (FOV_MAX - FOV_MIN) as f32).round() as i32,
        ),
        (ScreenId::Sound, id) if (SOUND_BASE..=SOUND_LAST_SLIDER).contains(&id) => {
            Action::SoundVolume((id - SOUND_BASE) as usize, value)
        }
        (ScreenId::Video, 1) => Action::MaxFps(fps_from_slider(value)),
        (ScreenId::Accessibility, ACCESS_SPEED_ID) => {
            Action::PanoramaSpeed(crate::settings::round_hundredths(value, 0.0, 1.0))
        }
        (ScreenId::Accessibility, ACCESS_BLUR_ID) => {
            Action::MenuBlur((value * 10.0).round() as i32)
        }
        (ScreenId::Accessibility, ACCESS_NOTIFICATION_TIME_ID) => {
            Action::NotificationTime(notification_time_from_slider(value))
        }
        (ScreenId::Accessibility, ACCESS_CHAT_DELAY_ID) => {
            Action::ChatDelay(chat_delay_from_slider(value))
        }
        _ => Action::None,
    }
}

// ---------------------------------------------------------------------------
// Accessibility
// ---------------------------------------------------------------------------

const ACCESS_PLACEHOLDER_BASE: u32 = 200;
const ACCESS_GUIDE_ID: u32 = 243;
/// `AccessibilityOptionsScreen` geometry on the measured 821x894 GUI: 25
/// widgets filled left then right per row, 150x20 cells at centre-155 and
/// centre+5, first row at 37 with a 25 px pitch. The title sits at 10 and the
/// header separator at 24; the two footer buttons are at `height - 26`.
const ACCESS_ROW_TOP: i32 = 37;
const ACCESS_ROW_PITCH: i32 = 25;
const ACCESS_TITLE_Y: i32 = 12;
/// `AccessibilityOptionsScreen` is an ordinary `OptionsSubScreen`: its
/// `OptionsList` starts at the 33 px header, and the header separator is
/// blitted two pixels above that list (`y = 31`), not at its own 24 px line.
const ACCESS_HEADER_BOTTOM: i32 = SUB_HEADER - 2;
/// Indices of the rows this renderer actually backs with a setting; every
/// other row is drawn from `ACCESS_OPTIONS` and reports a placeholder action.
const ACCESS_SUBTITLES_ID: u32 = ACCESS_PLACEHOLDER_BASE + 2;
const ACCESS_HIGH_CONTRAST_ID: u32 = ACCESS_PLACEHOLDER_BASE + 3;
const ACCESS_BLUR_ID: u32 = ACCESS_PLACEHOLDER_BASE + 4;
const ACCESS_CHAT_DELAY_ID: u32 = ACCESS_PLACEHOLDER_BASE + 9;
const ACCESS_NOTIFICATION_TIME_ID: u32 = ACCESS_PLACEHOLDER_BASE + 10;
const ACCESS_SPEED_ID: u32 = ACCESS_PLACEHOLDER_BASE + 20;
/// Chat Delay spans 0 s ("None") to 6 s in 0.1 s steps, like vanilla's slider.
const CHAT_DELAY_MAX: f32 = crate::settings::CHAT_DELAY_MAX;
/// Notification Time spans 0.5x..=10.0x in 0.1x steps.
const NOTIFICATION_TIME_MIN: f32 = crate::settings::NOTIFICATION_TIME_MIN;
const NOTIFICATION_TIME_MAX: f32 = crate::settings::NOTIFICATION_TIME_MAX;

#[derive(Clone, Copy)]
enum AccessControl {
    /// A plain button with no value suffix (`Controls...`).
    Button,
    /// A button that is visible but cannot be used, with the translated value
    /// in `value` explaining why (Narrator is not implemented here, and
    /// minecart rotation only applies inside a world).
    DisabledButton(&'static str),
    /// A cycle button that displays the translated value in `value`.
    Cycle(&'static str),
    /// A slider with a placeholder position and a literal value string.
    Slider(f32, &'static str),
    /// Closed captions (`options.showSubtitles`), backed by the setting.
    Subtitles,
    /// A background setting controls the label/value; the renderer only needs
    /// to know that it is a slider.
    NotificationTime,
    /// 0.0..=6.0 s slider; 0 reads as "None", everything else as "N.N seconds".
    ChatDelay,
    /// On/off toggle bound to the built-in High Contrast pack.
    HighContrast,
    /// Menu Background Blur, backed by `Settings::menu_blur` (0..=10).
    MenuBlur,
    /// Panorama Scroll Speed, backed by `Settings::panorama_speed`.
    PanoramaSpeed,
    /// `options.hideSplashTexts`, backed by `Settings::hide_splash`.
    HideSplash,
    /// `options.darkMojangStudiosBackgroundColor` ("Monochrome Logo"), backed
    /// by `Settings::monochrome_logo`.
    MonochromeLogo,
}

/// `AccessibilityOptionsScreen.getOptions` in 26.3, in the order the widgets
/// are added: 25 of them, so the last row has a single cell. Subtitles, High
/// Contrast, Menu Background Blur, Chat Delay, Notification Time and Panorama
/// Scroll Speed are real controls; the rest draw vanilla's values and report a
/// placeholder action when used.
const ACCESS_OPTIONS: [(&str, AccessControl); 25] = [
    (
        "options.narrator",
        AccessControl::DisabledButton("options.narrator.notavailable"),
    ),
    ("options.controls", AccessControl::Button),
    ("options.showSubtitles", AccessControl::Subtitles),
    (
        "options.accessibility.high_contrast",
        AccessControl::HighContrast,
    ),
    (
        "options.accessibility.menu_background_blurriness",
        AccessControl::MenuBlur,
    ),
    (
        "options.accessibility.text_background_opacity",
        AccessControl::Slider(0.5, "50%"),
    ),
    (
        "options.accessibility.text_background",
        AccessControl::Cycle("options.accessibility.text_background.chat"),
    ),
    ("options.chat.opacity", AccessControl::Slider(1.0, "100%")),
    ("options.chat.line_spacing", AccessControl::Slider(0.0, "0%")),
    ("options.chat.delay_none", AccessControl::ChatDelay),
    (
        "options.notifications.display_time",
        AccessControl::NotificationTime,
    ),
    ("options.viewBobbing", AccessControl::Cycle("options.on")),
    ("options.screenEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.fovEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.darknessEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.damageTiltStrength", AccessControl::Slider(1.0, "100%")),
    ("options.glintSpeed", AccessControl::Slider(0.5, "50%")),
    ("options.glintStrength", AccessControl::Slider(0.75, "75%")),
    (
        "options.hideLightningFlashes",
        AccessControl::Cycle("options.off"),
    ),
    (
        "options.darkMojangStudiosBackgroundColor",
        AccessControl::MonochromeLogo,
    ),
    (
        "options.accessibility.panorama_speed",
        AccessControl::PanoramaSpeed,
    ),
    ("options.hideSplashTexts", AccessControl::HideSplash),
    (
        "options.accessibility.narrator_hotkey",
        AccessControl::Cycle("options.on"),
    ),
    (
        "options.rotateWithMinecart",
        AccessControl::DisabledButton("options.off"),
    ),
    (
        "options.accessibility.high_contrast_block_outline",
        AccessControl::Cycle("options.off"),
    ),
];

fn chat_delay_label(assets: &Assets, seconds: f32) -> String {
    if seconds <= 0.0 {
        assets.text("options.chat.delay_none")
    } else {
        assets.text_args("options.chat.delay", &[&format!("{seconds:.1}")])
    }
}

fn chat_delay_value(settings: &Settings) -> f32 {
    (settings.chat_delay / CHAT_DELAY_MAX).clamp(0.0, 1.0)
}

fn chat_delay_from_slider(value: f32) -> f32 {
    (value.clamp(0.0, 1.0) * CHAT_DELAY_MAX * 10.0).round() / 10.0
}

fn notification_time_value(settings: &Settings) -> f32 {
    ((settings.notification_time - NOTIFICATION_TIME_MIN)
        / (NOTIFICATION_TIME_MAX - NOTIFICATION_TIME_MIN))
        .clamp(0.0, 1.0)
}

fn notification_time_from_slider(value: f32) -> f32 {
    let seconds = NOTIFICATION_TIME_MIN
        + value.clamp(0.0, 1.0) * (NOTIFICATION_TIME_MAX - NOTIFICATION_TIME_MIN);
    (seconds * 10.0).round() / 10.0
}

fn access_label(
    assets: &Assets,
    key: &str,
    control: AccessControl,
    settings: &Settings,
) -> String {
    match control {
        AccessControl::Button => assets.text(key),
        AccessControl::DisabledButton(value) | AccessControl::Cycle(value) => {
            format!("{}: {}", assets.text(key), assets.text(value))
        }
        AccessControl::Slider(_, value) => format!("{}: {value}", assets.text(key)),
        AccessControl::Subtitles => toggle_label(assets, key, settings.subtitles),
        AccessControl::NotificationTime => format!(
            "{}: {:.1}x",
            assets.text(key),
            settings.notification_time.clamp(0.0, NOTIFICATION_TIME_MAX)
        ),
        AccessControl::ChatDelay => chat_delay_label(assets, settings.chat_delay),
        // Vanilla's High Contrast button is just the built-in pack: applying it
        // in Resource Packs flips this switch and vice versa.
        AccessControl::HighContrast => toggle_label(
            assets,
            key,
            assets
                .packs
                .is_applied(crate::assets::pack::HIGH_CONTRAST_ID),
        ),
        // 0..=10, printed as "OFF", then 1 to 10 like the option itself.
        AccessControl::MenuBlur => {
            let value = if settings.menu_blur <= 0 {
                assets.text("options.off")
            } else {
                settings.menu_blur.clamp(1, 10).to_string()
            };
            format!("{}: {value}", assets.text(key))
        }
        AccessControl::PanoramaSpeed => format!(
            "{}: {}%",
            assets.text(key),
            (settings.panorama_speed.clamp(0.0, 1.0) * 100.0).round() as i32
        ),
        AccessControl::HideSplash => toggle_label(assets, key, settings.hide_splash),
        AccessControl::MonochromeLogo => {
            toggle_label(assets, key, settings.monochrome_logo)
        }
    }
}

/// Indices of the two accessibility rows that own a real setting.
const ACCESS_MONOCHROME_INDEX: usize = 19;
const ACCESS_HIDE_SPLASH_INDEX: usize = 21;

fn access_placeholder_key(id: u32) -> Option<&'static str> {
    let index = id.checked_sub(ACCESS_PLACEHOLDER_BASE)? as usize;
    ACCESS_OPTIONS.get(index).map(|(key, _)| *key)
}

/// The `<option key>.tooltip` string the language files attach to an option.
///
/// Text and presence both come from the loaded translations (the selected
/// locale, then the English fallback), which includes any resource pack's
/// `lang/<code>.json`: a pack can add a tooltip to an option that has none or
/// retranslate an existing one, and an option no file translates stays silent
/// instead of drawing its own key.
fn option_tooltip(assets: &Assets, key: &str) -> Option<String> {
    // Vanilla ships a macOS wording of the same narrator hotkey help.
    if key == "options.accessibility.narrator_hotkey" && cfg!(target_os = "macos") {
        if let Some(text) = assets.tooltip("options.accessibility.narrator_hotkey.mac.tooltip") {
            return Some(text);
        }
    }
    assets.tooltip(&format!("{key}.tooltip"))
}

pub fn accessibility_widgets(assets: &Assets, ui: Ui, settings: &Settings) -> Widgets {
    let mut widgets = Widgets::new();
    for (index, &(key, control)) in ACCESS_OPTIONS.iter().enumerate() {
        let rect = Rect::new(
            if index % 2 == 0 {
                ui.width / 2 - 155
            } else {
                ui.width / 2 + 5
            },
            ACCESS_ROW_TOP + (index / 2) as i32 * ACCESS_ROW_PITCH,
            150,
            20,
        );
        let id = ACCESS_PLACEHOLDER_BASE + index as u32;
        let label = access_label(assets, key, control, settings);
        match control {
            AccessControl::Slider(position, _) => widgets.slider(rect, label, position, id),
            AccessControl::NotificationTime => {
                widgets.slider(rect, label, notification_time_value(settings), id)
            }
            AccessControl::ChatDelay => {
                widgets.slider(rect, label, chat_delay_value(settings), id)
            }
            AccessControl::MenuBlur => {
                widgets.slider(rect, label, settings.menu_blur as f32 / 10.0, id)
            }
            AccessControl::PanoramaSpeed => widgets.slider(
                rect,
                label,
                settings.panorama_speed.clamp(0.0, 1.0),
                id,
            ),
            AccessControl::DisabledButton(_) => widgets.disabled_button(rect, label, id),
            AccessControl::Button
            | AccessControl::Cycle(_)
            | AccessControl::Subtitles
            | AccessControl::HighContrast
            | AccessControl::HideSplash
            | AccessControl::MonochromeLogo => widgets.button(rect, label, id),
        }
        if let Some(text) = option_tooltip(assets, key) {
            widgets.tooltip(id, text);
        }
    }

    // Accessibility Guide and Done, 26.3's footer pair (150x20 at `height-26`).
    widgets.button(
        Rect::new(ui.width / 2 - 154, ui.height - 26, 150, 20),
        assets.text("options.accessibility.link"),
        ACCESS_GUIDE_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 4, ui.height - 26, 150, 20),
        assets.text("gui.done"),
        DONE_ID,
    );
    widgets
}

pub fn render_accessibility(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    panorama: &Panorama,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        crate::gui::panorama::DEFAULT_FOV_DEGREES,
        background,
        settings.menu_blur * 10,
    );
    // The same 33 px header and separator as the other option sub-pages, with
    // the title centred in it.
    draw_section_from(
        &mut painter,
        assets,
        ui,
        ACCESS_HEADER_BOTTOM,
        ui.height - SUB_FOOTER,
        true,
    );
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.accessibility.title"),
        ui.width / 2,
        ACCESS_TITLE_Y,
        WHITE,
        true,
    );
    let widgets = accessibility_widgets(assets, ui, settings);
    widgets.render(&mut painter, assets, mouse, focused);
    // Drawn last so the tooltip sits above the list and the footer.
    widgets.render_tooltip(&mut painter, assets, mouse, ui);
}

pub fn click_accessibility(
    assets: &Assets,
    ui: Ui,
    settings: &Settings,
    mouse: (i32, i32),
    focus: &mut Option<u32>,
) -> Action {
    match accessibility_widgets(assets, ui, settings).hit(mouse) {
        Some(Hit::Slider(id, value)) => {
            *focus = Some(id);
            match id {
                ACCESS_SPEED_ID => {
                    Action::PanoramaSpeed(crate::settings::round_hundredths(value, 0.0, 1.0))
                }
                ACCESS_BLUR_ID => Action::MenuBlur((value * 10.0).round() as i32),
                ACCESS_NOTIFICATION_TIME_ID => {
                    Action::NotificationTime(notification_time_from_slider(value))
                }
                ACCESS_CHAT_DELAY_ID => Action::ChatDelay(chat_delay_from_slider(value)),
                other => access_placeholder_key(other)
                    .map(Action::Placeholder)
                    .unwrap_or(Action::None),
            }
        }
        Some(Hit::Click(id)) => {
            *focus = Some(id);
            match id {
                DONE_ID => Action::Pop,
                ACCESS_GUIDE_ID => Action::MissingScreen("options.accessibility.link"),
                ACCESS_SUBTITLES_ID => Action::ToggleSubtitles,
                other if other == ACCESS_PLACEHOLDER_BASE + ACCESS_HIDE_SPLASH_INDEX as u32 => {
                    Action::ToggleHideSplash
                }
                other
                    if other == ACCESS_PLACEHOLDER_BASE + ACCESS_MONOCHROME_INDEX as u32 =>
                {
                    Action::ToggleMonochromeLogo
                }
                ACCESS_HIGH_CONTRAST_ID => Action::HighContrast(
                    !assets.packs.is_applied(crate::assets::pack::HIGH_CONTRAST_ID),
                ),
                other => access_placeholder_key(other)
                    .map(Action::Placeholder)
                    .unwrap_or(Action::None),
            }
        }
        None => Action::None,
    }
}

// ---------------------------------------------------------------------------
// Language
// ---------------------------------------------------------------------------

/// The list's rectangle: full width, from the header's bottom edge to the
/// footer's top edge. Vanilla's list is an `ObjectSelectionList` sized
/// `width x (height - 36 - 53)` at `y = 36`.
pub fn language_list_rect(ui: Ui) -> Rect {
    let height = (ui.height - LANGUAGE_HEADER - LANGUAGE_FOOTER).max(20);
    Rect::new(0, LANGUAGE_HEADER, ui.width, height)
}

/// `AbstractSelectionList.getRowLeft` inside that box: the 270 px row column,
/// centred on the screen.
pub fn language_row_rect(ui: Ui) -> Rect {
    let list = language_list_rect(ui);
    Rect::new(
        list.x + list.w / 2 - LANGUAGE_ROW_WIDTH / 2,
        list.y,
        LANGUAGE_ROW_WIDTH,
        list.h,
    )
}

/// 26.3's `LanguageScreen` opens with the current language scrolled into view
/// instead of at the top of the list.
pub fn language_initial_scroll(assets: &Assets, ui: Ui, code: &str) -> f64 {
    let Some(index) = assets
        .lang
        .languages
        .iter()
        .position(|language| language.code == code)
    else {
        return 0.0;
    };
    // `centerScrollOn` runs in the list's constructor, before
    // `repositionElements` resizes it, so it centres on the `height - 33 - 53`
    // box the constructor was given and that scroll survives the resize.
    let constructed = (ui.height - 33 - LANGUAGE_FOOTER).max(1);
    // `centerScrollOn`: entry centre minus `height / 2.0`, in double precision.
    let target = index as f64 * LANGUAGE_ROW as f64 + LANGUAGE_ROW as f64 / 2.0
        - constructed as f64 / 2.0;
    target.clamp(0.0, language_max_scroll(assets.lang.languages.len(), ui) as f64)
}

/// `LanguageSelectScreen`'s 200x15 search box, centred in the 36 px header.
pub fn language_search_rect(ui: Ui) -> Rect {
    Rect::new(
        ui.width / 2 - LANGUAGE_SEARCH_WIDTH / 2,
        LANGUAGE_SEARCH_TOP,
        LANGUAGE_SEARCH_WIDTH,
        LANGUAGE_SEARCH_HEIGHT,
    )
}

/// The rows the search box leaves visible, as indices into
/// `assets.lang.languages`. `LanguageSelectionList.filter` keeps a language
/// when its `name (region)` line or its code contains the query.
pub fn filtered_language_indices(assets: &Assets, state: &LanguageState) -> Vec<usize> {
    let query = state.search.trim().to_lowercase();
    assets
        .lang
        .languages
        .iter()
        .enumerate()
        .filter(|(_, language)| {
            query.is_empty()
                || language.display().to_lowercase().contains(&query)
                || language.code.to_lowercase().contains(&query)
        })
        .map(|(index, _)| index)
        .collect()
}

/// `AbstractSelectionList.contentHeight`: the row heights plus the 2 px pad
/// above the first row and the same pad below the last one.
pub fn language_max_scroll(rows: usize, ui: Ui) -> i32 {
    let content = rows as i32 * LANGUAGE_ROW + 2 * LANGUAGE_FIRST_ROW;
    (content - language_list_rect(ui).h).max(0)
}

/// `AbstractScrollArea.scrollerHeight`: `height * height / contentHeight`
/// truncated, clamped to 32 px and leaving an 8 px tail.
pub fn language_scrollbar_height(list_height: i32, rows: usize) -> i32 {
    let content = (rows as i32 * LANGUAGE_ROW + 2 * LANGUAGE_FIRST_ROW).max(1);
    let height = (list_height * list_height) as f32 / content as f32;
    // `Mth.clamp(value, 32, height - 8)` caps first on the shorter list.
    (height as i32).max(32).min(list_height - 8)
}

pub fn language_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let mut widgets = Widgets::new();
    // The search box is the screen's first widget, which is why vanilla gives
    // it the initial focus and Tab moves from it to the footer buttons.
    widgets.text_field(language_search_rect(ui), LANGUAGE_SEARCH_ID);
    // 26.3 pairs Font Settings... with Done in the footer.
    widgets.button(
        Rect::new(ui.width / 2 - 154, ui.height - 28, 150, 20),
        assets.text("options.font"),
        LANGUAGE_FONT_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 4, ui.height - 28, 150, 20),
        assets.text("gui.done"),
        DONE_ID,
    );
    widgets
}

pub fn render_language(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    settings: &Settings,
    state: &LanguageState,
    panorama: &Panorama,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        crate::gui::panorama::DEFAULT_FOV_DEGREES,
        background,
        settings.menu_blur * 10,
    );
    let list = language_list_rect(ui);
    // `AbstractSelectionList.extractListBackground`/`extractListSeparators`:
    // the wash fills the list's own bounds and the separators sit just outside
    // them, two pixels above and below.
    draw_list_background(&mut painter, assets, list);

    // Header: the title, then the 200x15 search box below it.
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.language.title"),
        ui.width / 2,
        4,
        WHITE,
        true,
    );
    let search_focused = focused == Some(LANGUAGE_SEARCH_ID);
    crate::gui::worlds::draw_text_field(
        &mut painter,
        assets,
        language_search_rect(ui),
        &state.search,
        // The hint is only drawn while the box is not focused; vanilla opens
        // the page with the box focused and empty.
        Some(&assets.text("gui.language.search")),
        SEARCH_HINT,
        true,
        search_focused,
        state.search.chars().count(),
    );

    let rows = language_row_rect(ui);
    let matches = filtered_language_indices(assets, state);
    let wheel_max = language_max_scroll(matches.len(), ui);
    let scroll = state.scroll.clamp(0.0, wheel_max as f64);
    // Entries sit at whole-pixel offsets (`repositionEntries` truncates the
    // double scroll amount), which is what makes a thumb drag move smoothly.
    let scroll_px = scroll as i32;
    // `extractItem` passes white while the list is focused, `0xFF808080`
    // otherwise; the search box holds the initial focus.
    let selection = if state.list_focused {
        0xFFFF_FFFF
    } else {
        0xFF80_8080
    };

    painter.push_clip(list);
    let first = (scroll_px / LANGUAGE_ROW).max(0) as usize;
    let visible = list.h / LANGUAGE_ROW + 2;
    for (offset, index) in matches.iter().enumerate().skip(first).take(visible as usize) {
        let Some(language) = assets.lang.languages.get(*index) else {
            continue;
        };
        let y = list.y + LANGUAGE_FIRST_ROW + offset as i32 * LANGUAGE_ROW - scroll_px;
        let row = Rect::new(rows.x, y, rows.w, LANGUAGE_ROW);
        if language.code == settings.language {
            // `extractSelection`: a one-pixel border in the selection colour
            // around a black interior.
            painter.fill(&assets.white, row, selection);
            painter.fill(
                &assets.white,
                Rect::new(row.x + 1, row.y + 1, row.w - 2, row.h - 2),
                0xFF00_0000,
            );
        }
        // Vanilla draws `LanguageInfo.toComponent()`: `name (region)` from the
        // pack metadata; the font's bidi pass turns a right-to-left name into
        // visual order. The bitmap sheets and 26.3's unifont cover every script
        // the list ships; a name with no glyph at all falls back to the locale
        // code instead of a row of blank cells.
        let display = language.display();
        let label = if assets.font.covers(&display) {
            display
        } else {
            language.code.clone()
        };
        // `LanguageSelectionList.Entry` centres every label on the screen, not
        // on the row: `centeredText(font, language, width / 2, ...)`.
        assets.font.draw_centered(
            &mut painter,
            &label,
            ui.width / 2,
            y + 5,
            WHITE,
            true,
        );
    }
    painter.pop_clip();

    // Scrollbar: `scrollBarX()` is `getRowRight() + scrollbarWidth + 2`, the
    // 6 x list-height black `widget/scroller_background` goes down first, then
    // `widget/scroller` at `scrollBarY`. Both are six-pixel nine-slices with a
    // 1 px border, so the scroller keeps its inset bottom/right edge at any
    // height. `scrollerHeight` clamps to 32 px and leaves an 8 px tail.
    if wheel_max > 0 {
        let track = Rect::new(rows.x + rows.w + 8, list.y, 6, list.h);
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
        let thumb_h = language_scrollbar_height(list.h, matches.len());
        let travel = (list.h - thumb_h).max(0);
        let thumb_y = track.y + (scroll_px * travel / wheel_max).max(0);
        painter.nine_slice(
            &assets.scroller,
            Rect::new(track.x, thumb_y, track.w, thumb_h),
            0.0,
            0.0,
            6,
            32,
            1,
            1,
            WHITE,
        );
    }

    // The 53 px footer holds the wrapping warning and the button row, centred
    // as a `(9 + 8 + 20)` tall vertical layout. The warning is a `StringWidget`
    // in a `FrameLayout`, which centres with `floor((width - text) / 2)`; the
    // plain `draw_centered` rounding would put an odd-width warning one pixel
    // to the right.
    let warning = assets.text_args("options.languageAccuracyWarning", &[]);
    assets.font.draw(
        &mut painter,
        &warning,
        (ui.width - assets.font.width(&warning)) / 2,
        ui.height - LANGUAGE_FOOTER + 8,
        WARNING_GREY,
        true,
    );
    language_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

/// Row under the pointer in the language list (excluding its scrollbar), if
/// that row contains a real language.
pub fn language_row_at(
    assets: &Assets,
    ui: Ui,
    state: &LanguageState,
    mouse: (i32, i32),
) -> Option<usize> {
    let list = language_list_rect(ui);
    let rows = language_row_rect(ui);
    if !list.contains(mouse.0, mouse.1) || mouse.0 < rows.x || mouse.0 >= rows.x + rows.w {
        return None;
    }
    let top = list.y + LANGUAGE_FIRST_ROW;
    if mouse.1 < top {
        return None;
    }
    let scroll = state.scroll.max(0.0) as i32;
    let row = (mouse.1 - top + scroll) / LANGUAGE_ROW;
    filtered_language_indices(assets, state)
        .get(row as usize)
        .copied()
}

pub fn click_language(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &mut LanguageState,
    focus: &mut Option<u32>,
) -> Action {
    // `AbstractScrollArea.updateScrolling`: a press on the 6 px track starts a
    // thumb drag, and the list takes the focus so its selection border turns
    // white like it does for a row click.
    if language_scrollbar_at(assets, ui, state, mouse) {
        *focus = None;
        state.list_focused = true;
        state.scrolling = true;
        state.drag_y = mouse.1 as f64;
        return Action::None;
    }
    if let Some(Hit::Click(id)) = language_widgets(assets, ui).hit(mouse) {
        *focus = Some(id);
        // A widget took the focus from the list, so the selection border goes
        // back to grey (`AbstractSelectionList.isFocused`).
        state.list_focused = false;
        return match id {
            DONE_ID => Action::Pop,
            LANGUAGE_FONT_ID => Action::MissingScreen("options.font"),
            _ => Action::None,
        };
    }
    match language_row_at(assets, ui, state, mouse) {
        Some(index) => {
            // Clicking a row moves the highlight off the search box, exactly
            // like selecting any other control, and focuses the list.
            *focus = None;
            state.list_focused = true;
            Action::Language(index)
        }
        None => {
            if *focus == Some(LANGUAGE_SEARCH_ID) {
                *focus = None;
            }
            Action::None
        }
    }
}

/// `AbstractSelectionList` passes its entry height to `defaultSettings`, and
/// `scrollRate()` is half of that: one wheel notch moves 9 px of an 18 px row.
pub const LANGUAGE_SCROLL_RATE: i32 = LANGUAGE_ROW / 2;

pub fn scroll_language(assets: &Assets, ui: Ui, state: &mut LanguageState, direction: f32) {
    let max = language_max_scroll(filtered_language_indices(assets, state).len(), ui);
    let step = direction as f64 * LANGUAGE_SCROLL_RATE as f64;
    state.scroll = (state.scroll - step).clamp(0.0, max as f64);
}

/// The list's 6 px scrollbar track (`scrollBarX()`, `getRowRight() + 6 + 2`),
/// or `None` while everything fits and vanilla hides it.
pub fn language_scrollbar_rect(assets: &Assets, ui: Ui, state: &LanguageState) -> Option<Rect> {
    let rows = language_row_rect(ui);
    let list = language_list_rect(ui);
    let max = language_max_scroll(filtered_language_indices(assets, state).len(), ui);
    (max > 0).then(|| Rect::new(rows.x + rows.w + 8, list.y, 6, list.h))
}

/// `AbstractScrollArea.isOverScrollbar`: the right edge is inclusive and the
/// bottom edge is not.
pub fn language_scrollbar_at(
    assets: &Assets,
    ui: Ui,
    state: &LanguageState,
    mouse: (i32, i32),
) -> bool {
    language_scrollbar_rect(assets, ui, state).is_some_and(|bar| {
        mouse.0 >= bar.x
            && mouse.0 <= bar.x + bar.w
            && mouse.1 >= bar.y
            && mouse.1 < bar.y + bar.h
    })
}

/// `AbstractScrollArea.mouseDragged`: while the thumb is held, a drag above or
/// below the list jumps to the ends; inside it, the scroll amount follows the
/// pointer scaled by how much content a pixel of track covers.
pub fn drag_language(assets: &Assets, ui: Ui, state: &mut LanguageState, mouse_y: f64) {
    if !state.scrolling {
        return;
    }
    let list = language_list_rect(ui);
    let rows = filtered_language_indices(assets, state).len();
    let max = language_max_scroll(rows, ui);
    if max == 0 {
        state.scrolling = false;
        return;
    }
    if mouse_y < list.y as f64 {
        state.scroll = 0.0;
    } else if mouse_y > (list.y + list.h) as f64 {
        state.scroll = max as f64;
    } else {
        let thumb = language_scrollbar_height(list.h, rows);
        let travel = (list.h - thumb).max(1) as f64;
        let scale = (max as f64 / travel).max(1.0);
        state.scroll = (state.scroll + (mouse_y - state.drag_y) * scale)
            .clamp(0.0, max as f64);
    }
    state.drag_y = mouse_y;
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        accessibility_widgets, click_accessibility, click_language, click_options, click_video,
        drag_slider, fov_value_label, fps_from_slider, gui_scale_value, language_list_rect,
        next_backend, options_grid_top, options_top, options_widgets, LanguageState, ScreenId,
        OPTION_SPACING, VIDEO_TOP,
    };
    use crate::assets::Assets;
    use crate::gfx::BackendKind;
    use crate::gui::menu::{Action, LANGUAGE_ROW};
    use crate::gui::Ui;
    use crate::settings::Settings;

    fn assets() -> Assets {
        Assets::load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("assets")
    }

    fn no_focus() -> Option<u32> {
        None
    }

    #[test]
    fn language_search_filters_the_list() {
        let assets = assets();
        let mut state = LanguageState::default();
        let all = super::filtered_language_indices(&assets, &state);
        assert_eq!(all.len(), assets.lang.languages.len());
        state.search = "English".to_owned();
        let english = super::filtered_language_indices(&assets, &state);
        assert!(english
            .iter()
            .any(|index| assets.lang.languages[*index].code == "en_us"));
        assert!(english.len() < all.len());
        // The code matches too, so `en_gb` is reachable by typing its locale.
        state.search = "en_gb".to_owned();
        assert_eq!(super::filtered_language_indices(&assets, &state), vec![assets
            .lang
            .languages
            .iter()
            .position(|language| language.code == "en_gb")
            .expect("en_gb")]);
        state.search = "zzzz".to_owned();
        assert!(super::filtered_language_indices(&assets, &state).is_empty());
    }

    #[test]
    fn language_search_box_is_the_first_tabbable_widget() {
        let assets = assets();
        let ui = Ui {
            scale: 2,
            width: 821,
            height: 894,
        };
        let widgets = super::language_widgets(&assets, ui);
        assert_eq!(
            widgets.ids().first().copied(),
            Some(super::LANGUAGE_SEARCH_ID)
        );
    }

    #[test]
    fn clicking_away_from_the_language_search_box_moves_the_focus() {
        let assets = assets();
        let ui = Ui {
            scale: 2,
            width: 821,
            height: 894,
        };
        let mut state = LanguageState::default();
        let done = super::language_widgets(&assets, ui)
            .rect_of(super::DONE_ID)
            .expect("Done");
        let mut focus = Some(super::LANGUAGE_SEARCH_ID);
        let _ = super::click_language(
            &assets,
            ui,
            (done.x + 4, done.y + 4),
            &mut state,
            &mut focus,
        );
        assert_eq!(focus, Some(super::DONE_ID));
        // A click into the void drops it as well, like vanilla's `setFocused`.
        let mut focus = Some(super::LANGUAGE_SEARCH_ID);
        let _ = super::click_language(&assets, ui, (2, 2), &mut state, &mut focus);
        assert_eq!(focus, None);
    }

    #[test]
    fn tab_separator_stops_at_the_bar() {
        let ui = Ui {
            scale: 2,
            width: 821,
            height: 894,
        };
        let (bar, _) = super::tab_bar(ui, 3, 0);
        assert_eq!(
            super::separator_segments(ui, Some(bar)),
            [
                (0, bar.x),
                (bar.x + bar.w, ui.width - (bar.x + bar.w))
            ]
        );
        assert_eq!(
            super::separator_segments(ui, None),
            [(0, ui.width), (0, 0)]
        );
    }

    #[test]
    fn slider_maps_to_vanilla_steps() {
        assert_eq!(fps_from_slider(0.0), 10);
        assert_eq!(fps_from_slider(0.5), 140);
        assert_eq!(fps_from_slider(1.0), 260);
    }

    #[test]
    fn fov_uses_vanilla_value_labels() {
        let assets = assets();
        assert_eq!(fov_value_label(&assets, 70), "Normal");
        assert_eq!(fov_value_label(&assets, 110), "Quake Pro");
        assert_eq!(fov_value_label(&assets, 85), "85");
    }

    #[test]
    fn options_geometry_matches_vanilla_at_scale_three() {
        let assets = assets();
        // 26.3's layout, measured on a 1498x894 GUI capture: FOV row at 29,
        // grid rows at 91/115/139/163/187 and Done 26 px above the bottom.
        let ui = Ui::new(1642, 1788, 3);
        assert_eq!((ui.width, ui.height), (547, 596));
        assert_eq!(options_top(ui), 29);
        assert_eq!(options_grid_top(ui), 91);
        let settings = Settings::default();
        let widgets = options_widgets(&assets, ui, &settings);
        assert_eq!(widgets.center(super::FOV_ID), Some((194, 39)));
        assert_eq!(widgets.center(2), Some((194, 125)));
        assert_eq!(widgets.center(super::DONE_ID), Some((273, 580)));
    }

    #[test]
    fn options_grid_has_every_entry_including_mcrender() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        let widgets = options_widgets(&assets, ui, &settings);
        let ids = widgets.ids();
        // FOV, Online, the ten grid entries and Done. Telemetry was removed.
        assert_eq!(ids.len(), 13);
        for id in 0..10 {
            assert!(ids.contains(&id), "grid entry {id} missing from {ids:?}");
        }
        // MCRender takes 26.3's Telemetry Data cell (the ninth entry, beside
        // Credits & Attribution) and opens this renderer's own page.
        let center = widgets.center(8).expect("MCRender cell");
        assert_eq!(
            click_options(&assets, ui, &settings, center, &mut None),
            Action::Push(ScreenId::McRender)
        );
        // The cell beside it stays Credits & Attribution's own page.
        let center = widgets.center(9).expect("Credits cell");
        assert_eq!(
            click_options(&assets, ui, &settings, center, &mut None),
            Action::MissingScreen("options.credits_and_attribution")
        );
    }

    #[test]
    fn dragging_a_slider_continues_outside_its_rect() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        // The pointer is far outside the FOV groove in both directions; the
        // captured drag still maps it to 30 and 110 instead of stopping.
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Options,
                super::FOV_ID,
                -10_000,
                0,
                &super::SoundState::default()
            ),
            Action::OptionsFov(30)
        );
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Options,
                super::FOV_ID,
                10_000,
                0,
                &super::SoundState::default()
            ),
            Action::OptionsFov(110)
        );
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Accessibility,
                super::ACCESS_SPEED_ID,
                10_000,
                0,
                &super::SoundState::default()
            ),
            Action::PanoramaSpeed(1.0)
        );
        // Notification Time is also draggable; its centre is (0.5 + 10.0)/2,
        // snapped to the 0.1x step.
        let notification = super::accessibility_widgets(&assets, ui, &settings)
            .rect_of(super::ACCESS_NOTIFICATION_TIME_ID)
            .expect("notification slider");
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Accessibility,
                super::ACCESS_NOTIFICATION_TIME_ID,
                notification.center_x(),
                0,
                &super::SoundState::default()
            ),
            Action::NotificationTime(5.3)
        );
        // Chat Delay is draggable too, 0 s at its left end and 6 s at its right.
        let chat = super::accessibility_widgets(&assets, ui, &settings)
            .rect_of(super::ACCESS_CHAT_DELAY_ID)
            .expect("chat delay slider");
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Accessibility,
                super::ACCESS_CHAT_DELAY_ID,
                chat.x + 4,
                0,
                &super::SoundState::default()
            ),
            Action::ChatDelay(0.0)
        );
        assert_eq!(
            drag_slider(
                &assets,
                ui,
                &settings,
                ScreenId::Accessibility,
                super::ACCESS_CHAT_DELAY_ID,
                chat.x + chat.w - 1,
                0,
                &super::SoundState::default()
            ),
            Action::ChatDelay(6.0)
        );
    }

    #[test]
    fn submenu_chrome_matches_modern_proportions() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        assert_eq!((ui.width, ui.height), (547, 596));
        let settings = Settings::default();
        // 26.3's accessibility page: first row at 37 with a 25 px pitch, and a
        // 150x20 footer pair at `height - 26` (547/2-154 = 119).
        let access = accessibility_widgets(&assets, ui, &settings);
        let first = access.rect_of(super::ACCESS_PLACEHOLDER_BASE).expect("first row");
        assert_eq!((first.x, first.y), (ui.width / 2 - 155, 37));
        let done = access.rect_of(super::DONE_ID).expect("done");
        assert_eq!((done.x, done.y, done.w, done.h), (277, 570, 150, 20));
        let guide = access.rect_of(super::ACCESS_GUIDE_ID).expect("guide");
        assert_eq!((guide.x, guide.w), (119, 150));

        let video = super::video_widgets(&assets, ui, &settings, 0);
        assert_eq!(video.rect_of(super::TAB_BASE).expect("tab").y, 0);
        assert_eq!(video.rect_of(super::DONE_ID).expect("video done").w, 150);

        let language = super::language_widgets(&assets, ui);
        assert_eq!(language.rect_of(super::DONE_ID).expect("language done").w, 150);
        // 26.3's language page: the list box runs from the 36 px header's
        // bottom edge to the 53 px footer's top edge, and its rows are a
        // 270 px column centred on the screen.
        let list = language_list_rect(ui);
        assert_eq!((list.y, list.w), (super::LANGUAGE_HEADER, ui.width));
        assert_eq!(list.y + list.h, ui.height - super::LANGUAGE_FOOTER);
        let rows = super::language_row_rect(ui);
        assert_eq!((rows.x, rows.w, rows.y), (ui.width / 2 - 135, 270, list.y));
    }

    #[test]
    fn accessibility_has_every_vanilla_setting_plus_ours() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        let widgets = accessibility_widgets(&assets, ui, &settings);
        // 26.3's 25 rows (Narrator and Rotate with Minecarts are disabled, so
        // they are not in the Tab order) plus the Guide and Done buttons.
        assert_eq!(widgets.ids().len(), 25);
        assert!(!widgets.ids().contains(&super::ACCESS_PLACEHOLDER_BASE));
    }

    #[test]
    fn missing_screen_has_a_working_done_button() {
        let ui = Ui::new(854, 480, 0);
        let mut focus = None;
        assert_eq!(
            super::click_missing(ui, (ui.width / 2, ui.height - 17), &mut focus),
            Action::Pop
        );
        assert_eq!(focus, Some(super::DONE_ID));
    }

    #[test]
    fn options_buttons_route_to_screens() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let settings = Settings::default();
        let mid = ui.width / 2;
        // FOV is the top-left slider. Its middle is vanilla's 70 degrees.
        match click_options(
            &assets,
            ui,
            &settings,
            (mid - 79, options_top(ui) + 10),
            &mut no_focus(),
        ) {
            Action::OptionsFov(fov) => assert_eq!(fov, 70),
            other => panic!("expected an FOV change, got {other:?}"),
        }
        // Online... sits to its right, not in the grid.
        assert_eq!(
            click_options(
                &assets,
                ui,
                &settings,
                (mid + 80, options_top(ui) + 10),
                &mut no_focus(),
            ),
            Action::MissingScreen("options.online")
        );
        // First grid row is Skin Customization | Music & Sounds; the second is
        // Video Settings | Controls, matching vanilla 1.20.1.
        let grid = options_grid_top(ui);
        let video = (mid - 155 + 75, grid + OPTION_SPACING + 10);
        assert_eq!(
            click_options(&assets, ui, &settings, video, &mut no_focus()),
            Action::Push(ScreenId::Video)
        );
        let language = (mid - 155 + 75, grid + 2 * OPTION_SPACING + 10);
        assert_eq!(
            click_options(&assets, ui, &settings, language, &mut no_focus()),
            Action::Push(ScreenId::Language)
        );
        // Music & Sounds sits beside Skin Customization and opens its page.
        let sounds = (mid + 5 + 75, grid + 10);
        assert_eq!(
            click_options(&assets, ui, &settings, sounds, &mut no_focus()),
            Action::Push(ScreenId::Sound)
        );
        // The still-unimplemented screens respond as placeholders.
        let controls = (mid + 5 + 75, grid + OPTION_SPACING + 10);
        assert_eq!(
            click_options(&assets, ui, &settings, controls, &mut no_focus()),
            Action::MissingScreen("options.controls")
        );
        assert_eq!(
            click_options(
                &assets,
                ui,
                &settings,
                (ui.width / 2, ui.height - 26 + 10),
                &mut no_focus(),
            ),
            Action::Pop
        );
    }

    #[test]
    fn sound_screen_has_vanilla_rows() {
        use crate::audio::Category;

        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        let state = super::SoundState::default();
        let widgets = super::sound_widgets(&assets, ui, &settings, &state);
        // Master Volume is the big full-width row above the grid.
        let master = widgets.rect_of(super::SOUND_BASE).expect("master");
        assert_eq!(
            (master.x, master.y, master.w, master.h),
            (ui.width / 2 - 155, 37, 310, 20)
        );
        // Music | Jukebox/Note Blocks, 25 px below the big row.
        let music = widgets
            .rect_of(super::SOUND_BASE + Category::Music.index() as u32)
            .expect("music");
        assert_eq!((music.x, music.y, music.w), (ui.width / 2 - 155, 62, 150));
        let record = widgets
            .rect_of(super::SOUND_BASE + Category::Record.index() as u32)
            .expect("jukebox");
        assert_eq!((record.x, record.y), (ui.width / 2 + 5, 62));
        // Narrator/Voice and UI share the fifth row.
        let voice = widgets
            .rect_of(super::SOUND_BASE + Category::Voice.index() as u32)
            .expect("voice");
        assert_eq!((voice.x, voice.y), (ui.width / 2 - 155, 62 + 4 * 25));
        let ui_row = widgets
            .rect_of(super::SOUND_BASE + Category::Ui.index() as u32)
            .expect("ui");
        assert_eq!((ui_row.x, ui_row.y), (ui.width / 2 + 5, 62 + 4 * 25));
        // Device is another big row, then the toggles and the cycles.
        let device = widgets.rect_of(super::SOUND_DEVICE_ID).expect("device");
        assert_eq!(
            (device.x, device.y, device.w),
            (ui.width / 2 - 155, 62 + 5 * 25, 310)
        );
        let subtitles = widgets
            .rect_of(super::SOUND_SUBTITLES_ID)
            .expect("subtitles");
        assert_eq!(
            (subtitles.x, subtitles.y),
            (ui.width / 2 - 155, 62 + 6 * 25)
        );
        let directional = widgets
            .rect_of(super::SOUND_DIRECTIONAL_ID)
            .expect("directional audio");
        assert_eq!(
            (directional.x, directional.y),
            (ui.width / 2 + 5, 62 + 6 * 25)
        );
        let frequency = widgets
            .rect_of(super::SOUND_FREQUENCY_ID)
            .expect("music frequency");
        assert_eq!((frequency.x, frequency.y), (ui.width / 2 - 155, 62 + 7 * 25));
        let toast = widgets.rect_of(super::SOUND_TOAST_ID).expect("music toast");
        assert_eq!((toast.x, toast.y), (ui.width / 2 + 5, 62 + 7 * 25));
        // The default footer is a single 200 px Done, not a 150 px pair.
        assert_eq!(widgets.rect_of(super::DONE_ID).expect("done").w, 200);

        // The labels are the current vanilla strings, through the keys.
        assert_eq!(super::device_value(&assets, ""), "System Default");
        assert_eq!(
            super::device_value(&assets, "OpenAL Soft on Headphones"),
            "Headphones"
        );
        assert_eq!(
            super::toggle_label(&assets, "options.showSubtitles", false),
            "Closed Captions: OFF"
        );
        // The three cycles are cycle buttons: caption plus current value.
        assert_eq!(assets.text("options.audioDevice"), "Device");
        assert_eq!(assets.text("options.music_frequency"), "Music Frequency");
        assert_eq!(assets.text(settings.music_frequency.key()), "Default");
        assert_eq!(assets.text("options.musicToast"), "Music Toast");
        assert_eq!(assets.text(settings.music_toast.key()), "Never");
        // The renamed sound categories come from the current language file.
        assert_eq!(
            super::volume_label(&assets, Category::Voice, 1.0),
            "Narrator/Voice: 100%"
        );
        assert_eq!(
            super::volume_label(&assets, Category::Hostile, 1.0),
            "Hostile Mobs: 100%"
        );
        assert_eq!(
            super::volume_label(&assets, Category::Ui, 1.0),
            "UI: 100%"
        );

        // `percent_value` truncates and 0 is vanilla's "OFF".
        assert_eq!(
            super::volume_label(&assets, Category::Master, 1.0),
            "Master Volume: 100%"
        );
        assert_eq!(
            super::volume_label(&assets, Category::Master, 0.0),
            "Master Volume: OFF"
        );
        assert_eq!(
            super::volume_label(&assets, Category::Music, 0.99),
            "Music: 99%"
        );

        // Dragging the music slider's far right selects the music category.
        match super::click_sound(
            &assets,
            ui,
            &settings,
            (music.x + music.w - 1, music.y + 10),
            &mut no_focus(),
            &state,
        ) {
            Action::SoundVolume(index, value) => {
                assert_eq!(index, Category::Music.index());
                assert!(value > 0.99, "value {value}");
            }
            other => panic!("expected a music volume, got {other:?}"),
        }
        match super::click_sound(
            &assets,
            ui,
            &settings,
            (master.x + 4, master.y + 10),
            &mut no_focus(),
            &state,
        ) {
            Action::SoundVolume(index, value) => {
                assert_eq!(index, Category::Master.index());
                assert_eq!(value, 0.0);
            }
            other => panic!("expected a master volume, got {other:?}"),
        }
        // The Device row asks for the next device; the toggles flip and the
        // cycles move to the next value.
        assert_eq!(
            super::click_sound(
                &assets,
                ui,
                &settings,
                (device.x + 4, device.y + 10),
                &mut no_focus(),
                &state,
            ),
            Action::SoundDeviceNext
        );
        assert_eq!(
            super::click_sound(
                &assets,
                ui,
                &settings,
                (subtitles.x + 4, subtitles.y + 10),
                &mut no_focus(),
                &state,
            ),
            Action::ToggleSubtitles
        );
        assert_eq!(
            super::click_sound(
                &assets,
                ui,
                &settings,
                (directional.x + 4, directional.y + 10),
                &mut no_focus(),
                &state,
            ),
            Action::ToggleDirectionalAudio
        );
        assert_eq!(
            super::click_sound(
                &assets,
                ui,
                &settings,
                (frequency.x + 4, frequency.y + 10),
                &mut no_focus(),
                &state,
            ),
            Action::CycleMusicFrequency
        );
        assert_eq!(
            super::click_sound(
                &assets,
                ui,
                &settings,
                (toast.x + 4, toast.y + 10),
                &mut no_focus(),
                &state,
            ),
            Action::CycleMusicToast
        );
        // Left/right step a focused slider by one displayed percent.
        let half = Settings {
            sound_volumes: [1.0; Category::COUNT],
            ..Settings::default()
        };
        assert_eq!(
            super::adjust_slider(
                &half,
                ScreenId::Sound,
                super::SOUND_BASE + Category::Voice.index() as u32,
                1,
                0
            ),
            Action::SoundVolume(Category::Voice.index(), 1.0)
        );
        assert_eq!(
            super::adjust_slider(
                &half,
                ScreenId::Sound,
                super::SOUND_BASE + Category::Ui.index() as u32,
                1,
                0
            ),
            Action::SoundVolume(Category::Ui.index(), 1.0)
        );
    }

    #[test]
    fn sound_page_scrolls_when_it_does_not_fit() {
        // The default 854x480 window at scale 2 is 427x240 GUI pixels: eight
        // rows need 220 px and the list only shows 172, exactly like vanilla.
        let small = Ui::new(854, 480, 2);
        assert_eq!((small.width, small.height), (427, 240));
        assert_eq!(super::SOUND_CONTENT_HEIGHT, 220);
        // The list is bounded by the 33 px header and the 33 px footer, so a
        // 240 px GUI shows 170 of the 220 px of rows.
        assert_eq!(super::sound_max_scroll(small), 50);
        let mut state = super::SoundState::default();
        // Half a row per wheel notch, both ways, clamped to the list.
        super::scroll_sound(small, &mut state, -1.0);
        assert_eq!(state.scroll, 12);
        super::scroll_sound(small, &mut state, 1.0);
        assert_eq!(state.scroll, 0);
        for _ in 0..10 {
            super::scroll_sound(small, &mut state, -1.0);
        }
        assert_eq!(state.scroll, 50);
        // Scrolling moves the rows up by that amount.
        let assets = assets();
        let settings = Settings::default();
        let widgets = super::sound_widgets(&assets, small, &settings, &state);
        let toast = widgets
            .rect_of(super::SOUND_TOAST_ID)
            .expect("music toast");
        assert_eq!(toast.y, 62 + 7 * 25 - 50);
        // A taller window that fits never scrolls.
        let tall = Ui::new(1642, 1788, 3);
        assert_eq!(super::sound_max_scroll(tall), 0);
        // Below the clipped list only the footer's Done responds; a row that
        // is scrolled out of sight cannot be clicked.
        let at_top = super::SoundState::default();
        let toast_x = small.width / 2 + 5 + 4;
        assert_eq!(
            super::click_sound(
                &assets,
                small,
                &settings,
                (toast_x, 236),
                &mut no_focus(),
                &at_top,
            ),
            Action::None
        );
        assert_eq!(
            super::click_sound(
                &assets,
                small,
                &settings,
                (small.width / 2, small.height - 17),
                &mut no_focus(),
                &at_top,
            ),
            Action::Pop
        );
    }

    #[test]
    fn clicking_a_widget_remembers_focus() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let settings = Settings::default();
        let mut focus = None;
        let video = (
            ui.width / 2 - 155 + 75,
            options_grid_top(ui) + OPTION_SPACING + 10,
        );
        click_options(&assets, ui, &settings, video, &mut focus);
        assert_eq!(focus, Some(2));
        // Clicking empty space must not clear the last-used widget.
        click_options(&assets, ui, &settings, (5, ui.height - 5), &mut focus);
        assert_eq!(focus, Some(2));
        // The accessibility icon on the title and grid entry 7 open its page.
        assert_eq!(
            click_options(
                &assets,
                ui,
                &settings,
                (
                    ui.width / 2 + 5 + 75,
                    options_grid_top(ui) + 3 * OPTION_SPACING + 10
                ),
                &mut no_focus()
            ),
            Action::Push(ScreenId::Accessibility)
        );
    }

    #[test]
    fn video_tabs_and_apply_work() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let settings = Settings::default();
        // The two tabs sit in the Create New World tab strip at the top of the
        // screen, not under a title.
        let video = super::video_widgets(&assets, ui, &settings, 0);
        let graphics = video
            .rect_of(super::TAB_BASE + 1)
            .expect("Graphics tab");
        assert_eq!(graphics.y, 0);
        let graphics_tab = (graphics.center_x(), graphics.y + graphics.h / 2);
        assert_eq!(
            click_video(&assets, ui, graphics_tab, &settings, 0, &mut no_focus()),
            Action::Tab(1)
        );
        // The first row cycles the graphics backend.
        assert!(matches!(
            click_video(
                &assets,
                ui,
                (ui.width / 2, VIDEO_TOP + 10),
                &settings,
                1,
                &mut no_focus()
            ),
            Action::Backend(_)
        ));
        // Apply and Done share the footer, left and right.
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 - 80, ui.height - 17),
                &settings,
                1,
                &mut no_focus()
            ),
            Action::Apply
        );
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 + 80, ui.height - 17),
                &settings,
                1,
                &mut no_focus()
            ),
            Action::Done
        );
    }

    #[test]
    fn accessibility_sliders_apply_immediately() {
        let assets = assets();
        // The reference window: 23 rows fit without scrolling at GUI 547x596.
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        // Panorama Scroll Speed is row 10 on the left, Menu Background Blur
        // row 2 on the right; their centres are the middle of the groove.
        let speed_row = super::ACCESS_ROW_TOP + 10 * super::ACCESS_ROW_PITCH + 10;
        let blur_row = super::ACCESS_ROW_TOP + 2 * super::ACCESS_ROW_PITCH + 10;
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 80, speed_row),
                &mut no_focus()
            ),
            Action::PanoramaSpeed(0.5)
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 80, blur_row),
                &mut no_focus()
            ),
            Action::MenuBlur(5)
        );
        // Narrator is unavailable, so its grayed-out button does nothing.
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 80, super::ACCESS_ROW_TOP + 10),
                &mut no_focus()
            ),
            Action::None
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 80, ui.height - 17),
                &mut no_focus()
            ),
            Action::MissingScreen("options.accessibility.link")
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 + 80, ui.height - 17),
                &mut no_focus()
            ),
            Action::Pop
        );
    }

    #[test]
    fn arrow_steps_match_slider_units() {
        let settings = Settings::default();
        assert_eq!(
            super::adjust_slider(&settings, ScreenId::Options, super::FOV_ID, 1, 0),
            Action::OptionsFov(71)
        );
        assert_eq!(
            super::adjust_slider(&settings, ScreenId::Video, 1, -1, 0),
            Action::MaxFps(110)
        );
        assert_eq!(
            super::adjust_slider(&settings, ScreenId::Accessibility, super::ACCESS_SPEED_ID, -1, 0),
            Action::PanoramaSpeed(0.99)
        );
        assert_eq!(
            super::adjust_slider(&settings, ScreenId::Accessibility, super::ACCESS_BLUR_ID, 1, 0),
            Action::MenuBlur(6)
        );
        match super::adjust_slider(
            &settings,
            ScreenId::Accessibility,
            super::ACCESS_NOTIFICATION_TIME_ID,
            1,
            0,
        ) {
            Action::NotificationTime(value) => assert!((value - 1.1).abs() < 0.001),
            other => panic!("expected a notification-time change, got {other:?}"),
        }
        match super::adjust_slider(
            &settings,
            ScreenId::Accessibility,
            super::ACCESS_CHAT_DELAY_ID,
            1,
            0,
        ) {
            Action::ChatDelay(value) => assert!((value - 0.1).abs() < 0.001),
            other => panic!("expected a chat-delay change, got {other:?}"),
        }
        // Inert vanilla sliders have no backing state to adjust.
        assert_eq!(
            super::adjust_slider(
                &settings,
                ScreenId::Accessibility,
                super::ACCESS_PLACEHOLDER_BASE + 5,
                1,
                0
            ),
            Action::None
        );
    }

    #[test]
    fn accessibility_real_controls_use_vanilla_shapes() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        // Chat Delay is row 4 on the right, Notification Time row 5 on the
        // left.
        let row = super::ACCESS_ROW_TOP + 4 * super::ACCESS_ROW_PITCH + 10;
        let notification_row = super::ACCESS_ROW_TOP + 5 * super::ACCESS_ROW_PITCH + 10;
        // Chat Delay is a 0.0..=6.0 s slider: none by default, 6 s at the end.
        assert_eq!(super::chat_delay_value(&settings), 0.0);
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 + 9, row),
                &mut no_focus()
            ),
            Action::ChatDelay(0.0)
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 + 154, row),
                &mut no_focus()
            ),
            Action::ChatDelay(6.0)
        );
        // Notification Time is a 0.5x..=10.0x slider around the default 1.0x.
        assert!((super::notification_time_value(&settings) - 0.5 / 9.5).abs() < 1e-5);
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 151, notification_row),
                &mut no_focus()
            ),
            Action::NotificationTime(0.5)
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 6, notification_row),
                &mut no_focus()
            ),
            Action::NotificationTime(10.0)
        );
    }

    #[test]
    fn video_done_and_slider_work() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let settings = Settings::default();
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 + 80, ui.height - 17),
                &settings,
                0,
                &mut no_focus()
            ),
            Action::Done
        );
        // Max Framerate shares the first General row with GUI Scale, in the
        // right-hand half-width column.
        let slider = (ui.width / 2 + 80, VIDEO_TOP + 10);
        match click_video(&assets, ui, slider, &settings, 0, &mut no_focus()) {
            Action::MaxFps(fps) => assert!(fps >= 10 && fps <= 260),
            other => panic!("expected a frame-rate change, got {other:?}"),
        }
        // Debug is the right-hand cell of VSync's row on the General tab.
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 + 80, VIDEO_TOP + 25 + 10),
                &settings,
                0,
                &mut no_focus()
            ),
            Action::ToggleDebug
        );
        // …and it is not on the Graphics tab.
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 + 80, VIDEO_TOP + 25 + 10),
                &settings,
                1,
                &mut no_focus()
            ),
            Action::None
        );
    }

    #[test]
    fn gui_scale_preference_survives_a_small_window() {
        let assets = assets();
        // 640x480 supports scale 2 at most, but the stored preference stays 3.
        let ui = Ui::new(640, 480, 0);
        let mut settings = Settings::default();
        settings.gui_scale = 3;
        assert_eq!(gui_scale_value(&assets, &settings), "3");
        // Cycling from a value above the current maximum wraps to Auto.
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 - 80, VIDEO_TOP + 10),
                &settings,
                0,
                &mut no_focus()
            ),
            Action::GuiScale(0)
        );
    }

    #[test]
    fn backend_cycle_skips_disabled_entries() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let settings = Settings::default();
        let choices = BackendKind::visible_choices(&settings.disabled_backends);
        assert!(choices.len() >= 2);
        assert_eq!(next_backend(&settings), choices[1]);

        let mut disabled = settings.clone();
        disabled.disabled_backends = vec![choices[1].as_key().to_owned()];
        let filtered = BackendKind::visible_choices(&disabled.disabled_backends);
        assert!(!filtered.contains(&choices[1]));
        assert_eq!(next_backend(&disabled), filtered[1]);

        // Clicking the row returns the same next choice (Graphics tab, row 0).
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 - 80, VIDEO_TOP + 10),
                &disabled,
                2,
                &mut no_focus()
            ),
            Action::Backend(filtered[1])
        );
    }

    /// `AbstractSelectionList.mouseScrolled`: one notch is `scrollRate()`, the
    /// item height halved. The old code jumped a whole set of rows instead.
    #[test]
    fn language_wheel_scrolls_half_a_row() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let mut state = LanguageState::default();
        super::scroll_language(&assets, ui, &mut state, -1.0);
        assert_eq!(state.scroll, super::LANGUAGE_SCROLL_RATE as f64);
        assert_eq!(super::LANGUAGE_SCROLL_RATE, LANGUAGE_ROW / 2);
        super::scroll_language(&assets, ui, &mut state, 1.0);
        assert_eq!(state.scroll, 0.0);
        // Clamped to `contentHeight - height`, rows plus both 2 px pads.
        let max = super::language_max_scroll(assets.lang.languages.len(), ui);
        assert_eq!(max, assets.lang.languages.len() as i32 * LANGUAGE_ROW + 4 - language_list_rect(ui).h);
        state.scroll = (max - 2) as f64;
        super::scroll_language(&assets, ui, &mut state, -1.0);
        assert_eq!(state.scroll, max as f64);
    }

    /// The scrollbar is a drag target, not just decoration: pressing the track
    /// starts a drag and moving the pointer changes the scroll by less than a
    /// row, which is how vanilla scrolls "texture pixel" by texture pixel.
    #[test]
    fn language_scrollbar_can_be_dragged() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let bar = super::language_scrollbar_rect(&assets, ui, &LanguageState::default())
            .expect("the long language list overflows");
        let mut state = LanguageState::default();
        let mut focus = Some(super::LANGUAGE_SEARCH_ID);
        assert_eq!(
            click_language(&assets, ui, (bar.x + 2, bar.y + 10), &mut state, &mut focus),
            Action::None
        );
        assert!(state.scrolling);
        assert!(state.list_focused);
        super::drag_language(&assets, ui, &mut state, bar.y as f64 + 11.0);
        assert!(state.scroll > 0.0);
        assert!(state.scroll < LANGUAGE_ROW as f64 * 2.0);
        assert_ne!(state.scroll.fract(), 0.0);
        // Dragging past the bottom jumps to the last row, then clamps there.
        super::drag_language(&assets, ui, &mut state, (bar.y + bar.h + 50) as f64);
        let max = super::language_max_scroll(assets.lang.languages.len(), ui);
        assert_eq!(state.scroll, max as f64);
    }

    #[test]
    fn language_rows_select_locale() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let list = language_list_rect(ui);
        let rows = super::language_row_rect(ui);
        let mut state = LanguageState::default();
        // The rows start two pixels inside the list box.
        assert_eq!(
            click_language(
                &assets,
                ui,
                (rows.x + 10, list.y + 2 + 10),
                &mut state,
                &mut no_focus()
            ),
            Action::Language(0)
        );
        // Selecting a row focuses the list, which draws its border white;
        // the search box taking the focus again makes it grey.
        assert!(state.list_focused);
        let search = super::language_search_rect(ui);
        assert_eq!(
            click_language(
                &assets,
                ui,
                (search.x + search.w / 2, search.y + search.h / 2),
                &mut state,
                &mut no_focus()
            ),
            Action::None
        );
        assert!(!state.list_focused);
        assert_eq!(
            click_language(
                &assets,
                ui,
                (rows.x + 10, list.y + 2 + LANGUAGE_ROW * 2 + 4),
                &mut state,
                &mut no_focus()
            ),
            Action::Language(2)
        );
        // Outside the 270 px row column (or above the first row) nothing is
        // selected, which is what the narrower list changed.
        assert_eq!(
            click_language(&assets, ui, (rows.x - 10, list.y + 10), &mut state, &mut no_focus()),
            Action::None
        );
        assert_eq!(
            click_language(&assets, ui, (rows.x + 10, list.y), &mut state, &mut no_focus()),
            Action::None
        );
    }
}
