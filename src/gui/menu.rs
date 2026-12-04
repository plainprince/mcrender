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
//!   are 150 px wide at `height - 27`, 10 px apart. Two-pixel separator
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

use crate::assets::{Assets, Backdrop};
use crate::gfx::{BackendKind, Filter, Frame, Painter, PanoramaFaces};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{Hit, Widgets};
use crate::gui::{Rect, Ui};
use crate::settings::{MAX_FPS_UNLIMITED, Settings, FOV_MAX, FOV_MIN};

const WHITE: u32 = 0xFFFF_FFFF;
const GREY: u32 = 0xFF80_8080;
const DONE_ID: u32 = 90;
const APPLY_ID: u32 = 91;
/// The Video Settings "Debug" toggle (General tab, below VSync).
const DEBUG_ID: u32 = 3;
const ONLINE_ID: u32 = 95;
const FOV_ID: u32 = 96;
const TAB_BASE: u32 = 100;
const ROW_HEIGHT: i32 = 25;
const LANGUAGE_ROW: i32 = 24;
const VIDEO_TOP: i32 = 64;
const PANEL_WIDTH: i32 = 310;
// Modern `HeaderAndFooterLayout` and `OptionsList` proportions.
const SUB_HEADER: i32 = 33;
const SUB_FOOTER: i32 = 33;
// Original 1.20.1 title/list positions, kept while the modern section
// backgrounds and footer are drawn behind them. The content starts three
// pixels below the header separator's bottom edge, matching the visible
// section padding in the game.
const SUB_TITLE_Y: i32 = 20;
const SUB_CONTENT_TOP: i32 = 36;
const SUB_DONE_WIDTH: i32 = 150;
const TAB_WIDTH: i32 = 100;
const TAB_GAP: i32 = 4;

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
    "options.chat.title",
    "options.resourcepack",
    "options.accessibility.title",
    "options.credits_and_attribution",
    // This renderer's own page: accounts and the downloaded asset set. It
    // sits beside Credits & Attribution, at the end of the grid.
    "MCRender...",
];
const OPTION_ROWS: i32 = 5;
/// Vertical pitch of the Options grid: a 20 px cell plus 4 px bottom padding.
const OPTION_SPACING: i32 = 24;
/// Row between FOV/Online and the grid: a 26 px spacer plus 4 px padding.
const OPTION_TOP_GAP: i32 = 30;
/// `Done` gets 6 px of top padding after the last grid row.
const DONE_TOP_GAP: i32 = 6;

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
    /// A screen vanilla has but this renderer has not implemented. The title
    /// is stored in `App::missing_screen`.
    Missing,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    None,
    Push(ScreenId),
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
    pub scroll: i32,
}

impl Default for LanguageState {
    fn default() -> Self {
        Self { scroll: 0 }
    }
}

/// `OptionsList` scroll of the Music & Sounds page. Vanilla scrolls it like
/// any options page; eight 25 px rows need 220 px and a 427x240 GUI (the
/// default window at scale 2) only shows 172 of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundState {
    pub scroll: i32,
}

/// Vanilla's non-title menus draw the rotating panorama. The app blurs the
/// cubemap once in the background, so this is one full-resolution GPU
/// panorama draw per frame either way.
pub(crate) fn draw_background(
    painter: &mut Painter,
    panorama: &Panorama,
    fov_degrees: f32,
    blurred: Option<&Arc<PanoramaFaces>>,
    backdrop: Option<&Backdrop>,
    ui: Ui,
    blur: i32,
) {
    let faces = if blur > 2 {
        blurred.cloned().unwrap_or_else(|| panorama.faces.clone())
    } else {
        panorama.faces.clone()
    };
    painter.panorama(faces, panorama.yaw_degrees, 1.0, fov_degrees);

    // A pack's UI art is drawn over the panorama, 32 px per tile as vanilla's
    // `blit(..., 32, 32)` does. The game's own `menu_background.png` is a
    // translucent wash meant to sit over the blurred panorama, while an opaque
    // pack texture (Programmer Art's dirt, High Contrast's black) covers it.
    // It is never drawn *instead* of the panorama: its alpha would show the
    // clear colour, which is what turned a translucent default art into a
    // black screen. `options_background.png` is the 1.20.1 dirt at 25 %,
    // exactly like `Screen.renderDirtBackground`.
    if let Some(backdrop) = backdrop {
        let texture = &backdrop.texture;
        let tile = 32.0;
        let tiles_x = (ui.width as f32 / tile).ceil();
        let tiles_y = (ui.height as f32 / tile).ceil();
        painter.rect(
            texture,
            Rect::new(0, 0, ui.width, ui.height),
            [
                0.0,
                0.0,
                tiles_x * texture.width as f32,
                tiles_y * texture.height as f32,
            ],
            if backdrop.dim { 0xFF40_4040 } else { WHITE },
            Filter::Nearest,
        );
    }
}

/// Modern submenu chrome: only the 2 px header/footer separators. The 25 %
/// and 44 % black section washes are deliberately absent: they tint the
/// panorama even when it is sharp and make the background look muddy.
pub(crate) fn draw_submenu_chrome(painter: &mut Painter, assets: &Assets, ui: Ui) {
    // The option list is its own section: `menu_list_background` is a plain
    // wash (black at 44 % in vanilla, opaque black in High Contrast) bounded
    // by the two separators. Vanilla blits it declaring a 32x32 texture, so the
    // 16x16 art stretches 2x and repeats every 32 px; stretching a single
    // tile over the whole section turns Programmer Art's dirt list background
    // into one giant patch.
    let top = SUB_HEADER - 2;
    let height = (ui.height - SUB_FOOTER + 2 - top).max(0);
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
    painter.rect(
        &assets.header_separator,
        Rect::new(0, SUB_HEADER - 2, ui.width, 2),
        [0.0, 0.0, 32.0, 2.0],
        WHITE,
        Filter::Nearest,
    );
    painter.rect(
        &assets.footer_separator,
        Rect::new(0, ui.height - SUB_FOOTER, ui.width, 2),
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
const SOUND_LIST_BOTTOM: i32 = 32;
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

/// Vanilla's `OptionsSubScreen` Done button, in the 32 px footer.
fn sound_done(ui: Ui) -> Rect {
    Rect::new(
        ui.width / 2 - SUB_DONE_WIDTH / 2,
        ui.height - 27,
        SUB_DONE_WIDTH,
        20,
    )
}

/// How far the eight rows overflow the list, 0 when they all fit.
fn sound_max_scroll(ui: Ui) -> i32 {
    let visible = (ui.height - SOUND_LIST_BOTTOM - SUB_CONTENT_TOP).max(0);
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
        SUB_CONTENT_TOP,
        SOUND_MASTER_WIDTH,
        (ui.height - SOUND_LIST_BOTTOM - SUB_CONTENT_TOP).max(0),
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
    let top = SUB_CONTENT_TOP - scroll;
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
        panorama,
        settings.fov as f32,
        background,
        assets.backdrop.as_ref(),
        ui,
        settings.menu_blur,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.sounds.title"),
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    // `OptionsList` clips its rows between the header and the 32 px footer.
    let list = Rect::new(
        0,
        SUB_CONTENT_TOP,
        ui.width,
        (ui.height - SOUND_LIST_BOTTOM - SUB_CONTENT_TOP).max(0),
    );
    sound_widgets(assets, ui, settings, state).render_clipped(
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
        SUB_CONTENT_TOP,
        ui.width,
        (ui.height - SOUND_LIST_BOTTOM - SUB_CONTENT_TOP).max(0),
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

fn at(mut rect: Rect, y: i32) -> Rect {
    rect.y = y;
    rect
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// `OptionsScreen.init` top-aligns the whole grid at `height / 6 - 12` via a
/// `FrameLayout` with vertical alignment 0. This is not a fixed offset: a
/// 240 px-tall GUI puts the FOV row at 28, a 596 px-tall one at 87.
fn options_top(ui: Ui) -> i32 {
    ui.height / 6 - 12
}

/// The FOV/Online row is followed by a 30 px spacer cell, then the 5x2 grid.
fn options_grid_top(ui: Ui) -> i32 {
    options_top(ui) + OPTION_SPACING + OPTION_TOP_GAP
}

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
        at(left_column(ui), top),
        format!(
            "{}: {}",
            assets.text("options.fov"),
            fov_value_label(assets, settings.fov)
        ),
        fov.clamp(0.0, 1.0),
        FOV_ID,
    );
    widgets.button(
        at(right_column(ui), top),
        assets.text("options.online"),
        ONLINE_ID,
    );
    for (index, key) in OPTIONS_ENTRIES.iter().enumerate() {
        let column = if index % 2 == 0 {
            left_column(ui)
        } else {
            right_column(ui)
        };
        let y = options_grid_top(ui) + (index as i32 / 2) * OPTION_SPACING;
        widgets.button(at(column, y), assets.text(key), index as u32);
    }
    widgets.button(
        Rect::new(
            ui.width / 2 - 100,
            options_grid_top(ui) + OPTION_ROWS * OPTION_SPACING + DONE_TOP_GAP,
            200,
            20,
        ),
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
        panorama,
        settings.fov as f32,
        background,
        assets.backdrop.as_ref(),
        ui,
        settings.menu_blur,
    );
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.title"),
        ui.width / 2,
        15,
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
                9 => Action::Push(ScreenId::McRender),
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
        Rect::new(ui.width / 2 - SUB_DONE_WIDTH / 2, ui.height - 27, SUB_DONE_WIDTH, 20),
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
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    draw_background(
        &mut painter,
        panorama,
        fov_degrees,
        background,
        assets.backdrop.as_ref(),
        ui,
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
        "This screen is not implemented yet.",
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

    let total = VIDEO_TABS.len() as i32 * TAB_WIDTH + (VIDEO_TABS.len() as i32 - 1) * TAB_GAP;
    let start = ui.width / 2 - total / 2;
    for (index, label) in VIDEO_TABS.iter().enumerate() {
        widgets.tab(
            Rect::new(
                start + index as i32 * (TAB_WIDTH + TAB_GAP),
                SUB_CONTENT_TOP,
                TAB_WIDTH,
                20,
            ),
            *label,
            TAB_BASE + index as u32,
            index == tab,
        );
    }

    match tab {
        0 => {
            widgets.cycle(
                panel(ui, 0),
                assets.text("options.guiScale"),
                gui_scale_value(assets, settings),
                0,
            );
            let fps_value = (settings.max_fps.clamp(10, MAX_FPS_UNLIMITED) - 10) as f32 / 250.0;
            widgets.slider(panel(ui, 1), framerate_label(assets, settings), fps_value, 1);
            widgets.cycle(
                panel(ui, 2),
                assets.text("options.vsync"),
                settings.vsync_label(assets),
                2,
            );
            // A half-width toggle under the full-width rows, so the General
            // section keeps its shape. It applies at once, like the frame
            // chart it turns on.
            widgets.cycle(
                Rect::new(
                    ui.width / 2 - PANEL_WIDTH / 2,
                    VIDEO_TOP + 3 * ROW_HEIGHT,
                    150,
                    20,
                ),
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

    // Apply stays under the section, next to the other footer button.
    widgets.button(
        Rect::new(ui.width / 2 - 155, ui.height - 27, 150, 20),
        "Apply",
        APPLY_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 5, ui.height - 27, 150, 20),
        assets.text("gui.done"),
        DONE_ID,
    );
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
        panorama,
        fov_degrees,
        background,
        assets.backdrop.as_ref(),
        ui,
        blur,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.videoTitle"),
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    video_widgets(assets, ui, settings, tab).render(&mut painter, assets, mouse, focused);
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
            Action::MenuBlur((settings.menu_blur + direction).clamp(0, 100))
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
            Action::MenuBlur((value * 100.0).round() as i32)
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
const ACCESS_SPEED_ID: u32 = 240;
const ACCESS_BLUR_ID: u32 = 241;
const ACCESS_GUIDE_ID: u32 = 243;
// Rows 2, 8 and 9 in `ACCESS_OPTIONS` are real controls, not inert
// placeholders.
const ACCESS_HIGH_CONTRAST_ID: u32 = ACCESS_PLACEHOLDER_BASE + 2;
const ACCESS_CHAT_DELAY_ID: u32 = ACCESS_PLACEHOLDER_BASE + 8;
const ACCESS_NOTIFICATION_TIME_ID: u32 = ACCESS_PLACEHOLDER_BASE + 9;
/// Chat Delay spans 0 s ("None") to 6 s in 0.1 s steps, like vanilla's slider.
const CHAT_DELAY_MAX: f32 = crate::settings::CHAT_DELAY_MAX;
/// Notification Time spans 0.5x..=10.0x in 0.1x steps.
const NOTIFICATION_TIME_MIN: f32 = crate::settings::NOTIFICATION_TIME_MIN;
const NOTIFICATION_TIME_MAX: f32 = crate::settings::NOTIFICATION_TIME_MAX;

#[derive(Clone, Copy)]
enum AccessControl {
    /// A button that is visible but cannot be used, with the translated value
    /// in `value` explaining why (Narrator is not implemented here).
    DisabledButton(&'static str),
    /// A cycle button that displays the translated value in `value`.
    Cycle(&'static str),
    /// A slider with a placeholder position and a literal value string.
    Slider(f32, &'static str),
    /// A background setting controls the label/value; the renderer only needs
    /// to know that it is a slider.
    NotificationTime,
    /// 0.0..=6.0 s slider; 0 reads as "None", everything else as "N.N seconds".
    ChatDelay,
    /// On/off toggle bound to the built-in High Contrast pack.
    HighContrast,
}

/// `AccessibilityOptionsScreen.getOptions`, in the order the game adds them.
/// Chat Delay and Notification Time are real controls; the rest matches the
/// vanilla row pairings and values but is inert, reporting a placeholder
/// action when used. Panorama Scroll Speed and Menu Blur are appended after
/// this table by `accessibility_widgets`.
const ACCESS_OPTIONS: [(&str, AccessControl); 20] = [
    (
        "options.narrator",
        AccessControl::DisabledButton("options.narrator.notavailable"),
    ),
    ("options.showSubtitles", AccessControl::Cycle("options.off")),
    (
        "options.accessibility.high_contrast",
        AccessControl::HighContrast,
    ),
    ("options.autoJump", AccessControl::Cycle("options.off")),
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
    ("key.sneak", AccessControl::Cycle("options.key.hold")),
    ("key.sprint", AccessControl::Cycle("options.key.hold")),
    ("options.screenEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.fovEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.darknessEffectScale", AccessControl::Slider(1.0, "100%")),
    ("options.damageTiltStrength", AccessControl::Slider(1.0, "100%")),
    ("options.glintSpeed", AccessControl::Slider(0.5, "50%")),
    ("options.glintStrength", AccessControl::Slider(1.0, "100%")),
    (
        "options.hideLightningFlashes",
        AccessControl::Cycle("options.off"),
    ),
    (
        "options.darkMojangStudiosBackgroundColor",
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
        AccessControl::DisabledButton(value) | AccessControl::Cycle(value) => {
            format!("{}: {}", assets.text(key), assets.text(value))
        }
        AccessControl::Slider(_, value) => format!("{}: {value}", assets.text(key)),
        AccessControl::NotificationTime => format!(
            "{}: {:.1}x",
            assets.text(key),
            settings.notification_time.clamp(0.0, NOTIFICATION_TIME_MAX)
        ),
        AccessControl::ChatDelay => chat_delay_label(assets, settings.chat_delay),
        // Vanilla's High Contrast button is just the built-in pack: applying it
        // in Resource Packs flips this switch and vice versa.
        AccessControl::HighContrast => {
            let value = if assets
                .packs
                .is_applied(crate::assets::pack::HIGH_CONTRAST_ID)
            {
                "options.on"
            } else {
                "options.off"
            };
            format!("{}: {}", assets.text(key), assets.text(value))
        }
    }
}

fn access_placeholder_key(id: u32) -> Option<&'static str> {
    let index = id.checked_sub(ACCESS_PLACEHOLDER_BASE)? as usize;
    ACCESS_OPTIONS.get(index).map(|(key, _)| *key)
}

pub fn accessibility_widgets(assets: &Assets, ui: Ui, settings: &Settings) -> Widgets {
    let mut widgets = Widgets::new();

    // The first 20 rows are vanilla placeholders; the last three are the
    // settings this renderer actually owns. Panorama Scroll Speed is the
    // final vanilla row (21st), so it keeps its position.
    let placeholders: Vec<(String, AccessControl, u32)> = ACCESS_OPTIONS
        .iter()
        .enumerate()
        .map(|(index, &(key, control))| {
            (
                access_label(assets, key, control, settings),
                control,
                ACCESS_PLACEHOLDER_BASE + index as u32,
            )
        })
        .collect();
    for (row, pair) in placeholders.chunks(2).enumerate() {
        let y = SUB_CONTENT_TOP + row as i32 * 25;
        for (column, (label, control, id)) in pair.iter().enumerate() {
            let x = if column == 0 {
                ui.width / 2 - 155
            } else {
                ui.width / 2 + 5
            };
            let rect = Rect::new(x, y, 150, 20);
            match control {
                AccessControl::Slider(value, _) => {
                    widgets.slider(rect, label.clone(), *value, *id)
                }
                AccessControl::NotificationTime => widgets.slider(
                    rect,
                    label.clone(),
                    notification_time_value(settings),
                    *id,
                ),
                AccessControl::ChatDelay => widgets.slider(
                    rect,
                    label.clone(),
                    chat_delay_value(settings),
                    *id,
                ),
                AccessControl::DisabledButton(_) => {
                    widgets.disabled_button(rect, label.clone(), *id)
                }
                AccessControl::Cycle(_) | AccessControl::HighContrast => {
                    widgets.button(rect, label.clone(), *id)
                }
            }
        }
    }

    // Panorama Scroll Speed is vanilla's final row and spans both columns.
    let speed = settings.panorama_speed.clamp(0.0, 1.0);
    let speed_row = placeholders.len().div_ceil(2) as i32;
    // Panorama Scroll Speed and Menu Blur share one row instead of two
    // full-width rows.
    let y = SUB_CONTENT_TOP + speed_row * 25;
    widgets.slider(
        Rect::new(ui.width / 2 - 155, y, 150, 20),
        format!(
            "{}: {}%",
            assets.text("options.accessibility.panorama_speed"),
            (speed * 100.0).round() as i32
        ),
        speed,
        ACCESS_SPEED_ID,
    );
    widgets.slider(
        Rect::new(ui.width / 2 + 5, y, 150, 20),
        format!("Menu Blur: {}%", settings.menu_blur),
        settings.menu_blur as f32 / 100.0,
        ACCESS_BLUR_ID,
    );

    // Guide and Done sit together in the footer, matching 1.20.1.
    widgets.button(
        Rect::new(ui.width / 2 - 155, ui.height - 27, 150, 20),
        assets.text("options.accessibility.link"),
        ACCESS_GUIDE_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 5, ui.height - 27, 150, 20),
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
        panorama,
        settings.fov as f32,
        background,
        assets.backdrop.as_ref(),
        ui,
        settings.menu_blur,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.accessibility.title"),
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    accessibility_widgets(assets, ui, settings).render(&mut painter, assets, mouse, focused);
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
                ACCESS_BLUR_ID => Action::MenuBlur((value * 100.0).round() as i32),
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

pub fn language_list_rect(ui: Ui) -> Rect {
    let bottom = ui.height - 64;
    let height = (bottom - SUB_CONTENT_TOP).max(24);
    Rect::new(ui.width / 2 - 110, SUB_CONTENT_TOP, 220, height)
}

pub fn language_max_scroll(assets: &Assets, ui: Ui) -> i32 {
    let content = assets.lang.languages.len() as i32 * LANGUAGE_ROW;
    (content - language_list_rect(ui).h).max(0)
}

pub fn language_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let mut widgets = Widgets::new();
    widgets.button(
        Rect::new(
            ui.width / 2 - SUB_DONE_WIDTH / 2,
            ui.height - 27,
            SUB_DONE_WIDTH,
            20,
        ),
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
        panorama,
        settings.fov as f32,
        background,
        assets.backdrop.as_ref(),
        ui,
        settings.menu_blur,
    );
    draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        &assets.text("options.language"),
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );

    let list = language_list_rect(ui);
    let wheel_max = language_max_scroll(assets, ui);
    let scroll = state.scroll.clamp(0, wheel_max);
    let languages = &assets.lang.languages;
    let hovered = list.contains(mouse.0, mouse.1);

    painter.push_clip(list);
    let first = (scroll / LANGUAGE_ROW).max(0) as usize;
    let visible = list.h / LANGUAGE_ROW + 2;
    for (offset, language) in languages.iter().enumerate().skip(first).take(visible as usize) {
        let y = list.y + offset as i32 * LANGUAGE_ROW - scroll;
        let row = Rect::new(list.x, y, list.w - 7, LANGUAGE_ROW);
        if !hovered || !row.contains(mouse.0, mouse.1) {
            if language.code == settings.language {
                painter.fill(&assets.white, row, 0x40_FFFF_00);
            }
        } else {
            painter.fill(&assets.white, row, 0x40_FF_FF_FF);
        }
        let color = if language.code == settings.language {
            0xFFFF_FF00
        } else {
            WHITE
        };
        // The bitmap font only covers the first 256 code points; languages
        // outside Latin-1 are identified by their locale code instead of a row
        // of missing glyphs.
        let display = language.display();
        // `ascii.png` covers code points 0..255; anything beyond needs the
        // unicode font, which this renderer does not ship.
        let label = if display.chars().all(|ch| (ch as u32) < 256) {
            display
        } else {
            language.code.clone()
        };
        assets.font.draw(&mut painter, &label, row.x + 4, row.y + 8, color, true);
    }
    painter.pop_clip();

    // Scrollbar: track plus a proportional thumb.
    let track = Rect::new(list.x + list.w - 6, list.y, 6, list.h);
    painter.fill(&assets.white, track, 0xFF00_0000);
    if wheel_max > 0 {
        let thumb_h = (list.h as f32 * list.h as f32 / (languages.len() as f32 * LANGUAGE_ROW as f32))
            .clamp(16.0, list.h as f32) as i32;
        let travel = (list.h - thumb_h).max(0);
        let thumb_y = track.y + (scroll as f32 / wheel_max as f32 * travel as f32) as i32;
        painter.fill(
            &assets.white,
            Rect::new(track.x, thumb_y, track.w, thumb_h),
            0xFF80_8080,
        );
    }

    assets.font.draw_centered(
        &mut painter,
        &assets.text_args("options.languageWarning", &[]),
        ui.width / 2,
        ui.height - 56,
        GREY,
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
    if !list.contains(mouse.0, mouse.1) || mouse.0 >= list.x + list.w - 7 {
        return None;
    }
    let scroll = state.scroll.max(0);
    let row = (mouse.1 - list.y + scroll) / LANGUAGE_ROW;
    if row < 0 {
        return None;
    }
    let index = row as usize;
    (index < assets.lang.languages.len()).then_some(index)
}

pub fn click_language(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &LanguageState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(DONE_ID)) = language_widgets(assets, ui).hit(mouse) {
        *focus = Some(DONE_ID);
        return Action::Pop;
    }
    match language_row_at(assets, ui, state, mouse) {
        Some(index) => Action::Language(index),
        None => Action::None,
    }
}

pub fn scroll_language(assets: &Assets, ui: Ui, state: &mut LanguageState, direction: f32) {
    let max = language_max_scroll(assets, ui);
    let step = LANGUAGE_ROW * 3;
    state.scroll = (state.scroll - direction.signum() as i32 * step).clamp(0, max);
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
        // A 1642x1788 window at scale 3 is 547x596 GUI pixels, exactly the
        // live 1.20.1 reference capture used while fixing the layout.
        let ui = Ui::new(1642, 1788, 3);
        assert_eq!((ui.width, ui.height), (547, 596));
        assert_eq!(options_top(ui), 87);
        assert_eq!(options_grid_top(ui), 141);
        let settings = Settings::default();
        let widgets = options_widgets(&assets, ui, &settings);
        assert_eq!(widgets.center(super::FOV_ID), Some((193, 97)));
        assert_eq!(widgets.center(2), Some((193, 175)));
        assert_eq!(widgets.center(super::DONE_ID), Some((273, 277)));
        // Done sits at y = 267, not at the bottom of the screen.
        assert_eq!(options_grid_top(ui) + 5 * OPTION_SPACING + 6, 267);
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
        // The last cell sits beside Credits & Attribution and opens this
        // renderer's own page.
        let center = widgets.center(9).expect("MCRender cell");
        assert_eq!(
            click_options(&assets, ui, &settings, center, &mut None),
            Action::Push(ScreenId::McRender)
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
        // 33 px header, first row 3 px below it, 25 px rows, 33 px footer
        // and two 150x20 footer buttons at h-27 (547/2-155 = 118).
        let access = accessibility_widgets(&assets, ui, &settings);
        let first = access.rect_of(super::ACCESS_PLACEHOLDER_BASE).expect("first row");
        assert_eq!((first.x, first.y), (ui.width / 2 - 155, 36));
        let done = access.rect_of(super::DONE_ID).expect("done");
        assert_eq!((done.x, done.y, done.w, done.h), (278, 569, 150, 20));
        let guide = access.rect_of(super::ACCESS_GUIDE_ID).expect("guide");
        assert_eq!((guide.x, guide.w), (118, 150));

        let video = super::video_widgets(&assets, ui, &settings, 0);
        assert_eq!(video.rect_of(super::TAB_BASE).expect("tab").y, 36);
        assert_eq!(video.rect_of(super::DONE_ID).expect("video done").w, 150);

        let language = super::language_widgets(&assets, ui);
        assert_eq!(language.rect_of(super::DONE_ID).expect("language done").w, 150);
        assert_eq!(language_list_rect(ui).y, 36);
    }

    #[test]
    fn accessibility_has_every_vanilla_setting_plus_ours() {
        let assets = assets();
        let ui = Ui::new(1642, 1788, 3);
        let settings = Settings::default();
        let widgets = accessibility_widgets(&assets, ui, &settings);
        // 20 vanilla rows + panorama speed + menu blur, plus the Accessibility
        // Guide and Done buttons. Narrator is visible but disabled, so it is
        // not in the Tab order.
        assert_eq!(widgets.ids().len(), 23);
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
            (mid - 80, options_top(ui) + 10),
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
                (
                    ui.width / 2,
                    grid + 5 * OPTION_SPACING + super::DONE_TOP_GAP + 10
                ),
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
            (ui.width / 2 - 155, 36, 310, 20)
        );
        // Music | Jukebox/Note Blocks, 25 px below the big row.
        let music = widgets
            .rect_of(super::SOUND_BASE + Category::Music.index() as u32)
            .expect("music");
        assert_eq!((music.x, music.y, music.w), (ui.width / 2 - 155, 61, 150));
        let record = widgets
            .rect_of(super::SOUND_BASE + Category::Record.index() as u32)
            .expect("jukebox");
        assert_eq!((record.x, record.y), (ui.width / 2 + 5, 61));
        // Narrator/Voice and UI share the fifth row.
        let voice = widgets
            .rect_of(super::SOUND_BASE + Category::Voice.index() as u32)
            .expect("voice");
        assert_eq!((voice.x, voice.y), (ui.width / 2 - 155, 61 + 4 * 25));
        let ui_row = widgets
            .rect_of(super::SOUND_BASE + Category::Ui.index() as u32)
            .expect("ui");
        assert_eq!((ui_row.x, ui_row.y), (ui.width / 2 + 5, 61 + 4 * 25));
        // Device is another big row, then the toggles and the cycles.
        let device = widgets.rect_of(super::SOUND_DEVICE_ID).expect("device");
        assert_eq!(
            (device.x, device.y, device.w),
            (ui.width / 2 - 155, 61 + 5 * 25, 310)
        );
        let subtitles = widgets
            .rect_of(super::SOUND_SUBTITLES_ID)
            .expect("subtitles");
        assert_eq!(
            (subtitles.x, subtitles.y),
            (ui.width / 2 - 155, 61 + 6 * 25)
        );
        let directional = widgets
            .rect_of(super::SOUND_DIRECTIONAL_ID)
            .expect("directional audio");
        assert_eq!(
            (directional.x, directional.y),
            (ui.width / 2 + 5, 61 + 6 * 25)
        );
        let frequency = widgets
            .rect_of(super::SOUND_FREQUENCY_ID)
            .expect("music frequency");
        assert_eq!((frequency.x, frequency.y), (ui.width / 2 - 155, 61 + 7 * 25));
        let toast = widgets.rect_of(super::SOUND_TOAST_ID).expect("music toast");
        assert_eq!((toast.x, toast.y), (ui.width / 2 + 5, 61 + 7 * 25));
        assert_eq!(widgets.rect_of(super::DONE_ID).expect("done").w, 150);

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
        assert_eq!(super::sound_max_scroll(small), 48);
        let mut state = super::SoundState::default();
        // Half a row per wheel notch, both ways, clamped to the list.
        super::scroll_sound(small, &mut state, -1.0);
        assert_eq!(state.scroll, 12);
        super::scroll_sound(small, &mut state, 1.0);
        assert_eq!(state.scroll, 0);
        for _ in 0..10 {
            super::scroll_sound(small, &mut state, -1.0);
        }
        assert_eq!(state.scroll, 48);
        // Scrolling moves the rows up by that amount.
        let assets = assets();
        let settings = Settings::default();
        let widgets = super::sound_widgets(&assets, small, &settings, &state);
        let toast = widgets
            .rect_of(super::SOUND_TOAST_ID)
            .expect("music toast");
        assert_eq!(toast.y, 61 + 7 * 25 - 48);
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
        let total = 2 * 100 + 4;
        let start = ui.width / 2 - total / 2;
        let graphics_tab = (start + 104 + 50, 40);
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
        // Panorama Scroll Speed and Menu Blur share row 10: speed on the left,
        // blur on the right. 100% is the far right of each groove.
        let speed_row = super::SUB_CONTENT_TOP + 10 * 25 + 10;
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
                (ui.width / 2 + 80, speed_row),
                &mut no_focus()
            ),
            Action::MenuBlur(50)
        );
        // Narrator is unavailable, so its grayed-out button does nothing.
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 80, super::SUB_CONTENT_TOP + 10),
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
            Action::MenuBlur(51)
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
                super::ACCESS_PLACEHOLDER_BASE + 4,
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
        let row = super::SUB_CONTENT_TOP + 4 * 25 + 10;
        // Chat Delay is a 0.0..=6.0 s slider: none by default, 6 s at the end.
        assert_eq!(super::chat_delay_value(&settings), 0.0);
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 151, row),
                &mut no_focus()
            ),
            Action::ChatDelay(0.0)
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 - 6, row),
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
                (ui.width / 2 + 9, row),
                &mut no_focus()
            ),
            Action::NotificationTime(0.5)
        );
        assert_eq!(
            click_accessibility(
                &assets,
                ui,
                &settings,
                (ui.width / 2 + 154, row),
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
        // Max Framerate is the second row of the General page.
        let slider = (ui.width / 2, VIDEO_TOP + 25 + 10);
        match click_video(&assets, ui, slider, &settings, 0, &mut no_focus()) {
            Action::MaxFps(fps) => assert!(fps >= 10 && fps <= 260),
            other => panic!("expected a frame-rate change, got {other:?}"),
        }
        // Debug is the half-width toggle below VSync, on the General tab.
        assert_eq!(
            click_video(
                &assets,
                ui,
                (ui.width / 2 - 120, VIDEO_TOP + 3 * 25 + 10),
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
                (ui.width / 2 - 120, VIDEO_TOP + 3 * 25 + 10),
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

    #[test]
    fn language_rows_select_locale() {
        let assets = assets();
        let ui = Ui::new(854, 480, 0);
        let list = language_list_rect(ui);
        let state = LanguageState::default();
        assert_eq!(
            click_language(
                &assets,
                ui,
                (list.x + 10, list.y + 10),
                &state,
                &mut no_focus()
            ),
            Action::Language(0)
        );
        assert_eq!(
            click_language(
                &assets,
                ui,
                (list.x + 10, list.y + LANGUAGE_ROW * 2 + 4),
                &state,
                &mut no_focus()
            ),
            Action::Language(2)
        );
    }
}
