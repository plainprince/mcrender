//! Windowed application loop (winit) driving the selected backend.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

use crate::assets::{Assets, Texture};
use crate::audio::{Category, Engine};
use crate::gfx::renderer::Renderer;
use crate::gfx::{BackendKind, Frame, Painter, PanoramaFaces};
use crate::gui::background;
use crate::gui::config::{Mode, Session};
use crate::gui::debug::{self, FrameStats, MemoryStats};
use crate::gui::menu::{self, Action as MenuAction, LanguageState, ScreenId, SoundState};
use crate::gui::packscreen::{self, PackScreenState};
use crate::gui::title::{Action, TitleScreen};
use crate::gui::widget::{Hit, Widgets};
use crate::gui::worlds;
use crate::gui::Ui;
use crate::settings::{MAX_FPS_UNLIMITED, Settings, FOV_MAX, FOV_MIN};
use crate::Options;

pub fn run(
    assets: Assets,
    title: TitleScreen,
    options: Options,
    settings: Settings,
    settings_path: PathBuf,
    accounts: crate::accounts::Accounts,
) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|err| err.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(
        Some(assets),
        Some(title),
        options,
        settings,
        settings_path,
        accounts,
    );
    event_loop.run_app(&mut app).map_err(|err| err.to_string())
}

/// Start on the boot screen: the assets are downloaded into `assets_root`
/// before anything else is drawn. The normal title screen takes over in the
/// same window once the download finishes.
pub fn run_boot(
    options: Options,
    settings: Settings,
    settings_path: PathBuf,
    accounts: crate::accounts::Accounts,
) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|err| err.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(None, None, options, settings, settings_path, accounts);
    let root = app.options.assets_root.clone();
    app.mcr.start_download(&root, false);
    event_loop.run_app(&mut app).map_err(|err| err.to_string())
}

/// Render one frame of the title screen, or of the `--screen` menu, without a
/// window. `--screenshot` draws through the same code as the window loop, so
/// menus capture exactly what they would show interactively (`--cursor`
/// included) instead of the title screen.
pub fn render_still(
    assets: Assets,
    title: TitleScreen,
    options: Options,
    settings: Settings,
    settings_path: PathBuf,
    accounts: crate::accounts::Accounts,
) -> Result<Frame, String> {
    let width = options.width.max(1);
    let height = options.height.max(1);
    let mut app = App::new(
        Some(assets),
        Some(title),
        options,
        settings,
        settings_path,
        accounts,
    );
    let ui = Ui::new(width, height, app.settings.gui_scale);
    let mut frame = Frame::new(width, height, ui.scale);
    // `mouse_gui` divides by the GUI scale: `--cursor` is in physical pixels,
    // and menu hovers are hit-tested in GUI pixels like the windowed loop.
    let mouse = app.mouse_gui(ui);
    app.render_screen(
        &mut frame,
        ui,
        mouse,
        crate::gui::panorama::DEFAULT_FOV_DEGREES,
        None,
    );
    Ok(frame)
}

impl App {
    fn new(
        assets: Option<Assets>,
        title: Option<TitleScreen>,
        options: Options,
        mut settings: Settings,
        settings_path: PathBuf,
        accounts: crate::accounts::Accounts,
    ) -> Self {
        let options_capture = options.capture.is_some();
        if options.gui_scale > 0 {
            settings.gui_scale = options.gui_scale;
        }
        // `--debug` starts with the overlay the Video Settings toggle controls,
        // so the page shows it as on from the first frame.
        if options.debug {
            settings.debug = true;
        }
        if options.backend_explicit {
            // Reflect the pinned backend in Video Settings without persisting it;
            // choosing a backend there writes the setting and switches in place.
            settings.backend = options.backend.as_key().to_owned();
        }

        // A sub-screen pushed directly by `--screen` keeps the pages it is
        // normally reached through underneath it, so Cancel/Escape walks back
        // the same way a click would.
        let mut screens: Vec<ScreenId> = match options.screen {
            Some(screen @ (ScreenId::Customize
            | ScreenId::GameRules
            | ScreenId::Experiments
            | ScreenId::DataPacks)) => vec![ScreenId::CreateWorld, screen],
            Some(ScreenId::Presets) => vec![
                ScreenId::CreateWorld,
                ScreenId::Customize,
                ScreenId::Presets,
            ],
            Some(screen) => vec![screen],
            None => Vec::new(),
        };
        // The customize captures need the world type that carries an editor.
        let mut create_world = worlds::CreateWorldState::default();
        if let Some(tab) = options.screen_tab {
            create_world.tab = tab.min(2);
        }
        if let Some(world_type) = options.screen_world_type {
            create_world.world_type = world_type.min(4);
        }
        let customize_kind = worlds::customize_kind(create_world.world_type)
            .unwrap_or(worlds::CustomizeKind::Flat);
        let mut customize = worlds::CustomizeState::default();
        if customize_kind == worlds::CustomizeKind::SingleBiome {
            // `setSelected` scrolls the generator's own biome into view.
            let ui = Ui::new(
                options.width.max(1),
                options.height.max(1),
                settings.gui_scale,
            );
            customize.biome_scroll = worlds::initial_biome_scroll(ui);
        }
        // No stored account and the chooser was not skipped: ask once at
        // startup instead of leaving the game without an identity.
        let wants_accounts = assets.is_some() && accounts.list.is_empty() && screens.is_empty();
        if wants_accounts {
            screens.push(ScreenId::FirstAccount);
        }
        // A page opened through `--screen` behaves like one opened by a click:
        // `LanguageSelectScreen` and `PackSelectionScreen` focus their search
        // boxes in `init`.
        let initial_focus = match screens.last().copied() {
            Some(ScreenId::Language) => Some(menu::LANGUAGE_SEARCH_ID),
            Some(ScreenId::ResourcePack) => Some(packscreen::SEARCH_ID),
            Some(ScreenId::CreateWorld) if options.screen_tab.unwrap_or(0) == 0 => {
                Some(worlds::CREATE_NAME_ID)
            }
            // The buffet editor focuses its search box in `init`.
            Some(ScreenId::Customize)
                if options.screen_world_type == Some(4)
                    && customize_kind == worlds::CustomizeKind::SingleBiome =>
            {
                Some(worlds::CUSTOMIZE_BIOME_SEARCH_ID)
            }
            _ => None,
        };
        // `--screen realms` opens the page the Realms button leads to, which
        // normally only exists as the result of that click.
        let (missing_screen, missing_body) = if screens.last().copied() == Some(ScreenId::Missing) {
            (
                assets
                    .as_ref()
                    .map(|assets| assets.text("menu.online"))
                    .unwrap_or_default(),
                "MCRender has no Realms support.".to_owned(),
            )
        } else {
            (String::new(), String::new())
        };
        let video = VideoState::new(&settings);
        // The disk cache is keyed by the source pixels as well as the parameters,
        // so a resource-pack edit cannot silently reuse old blurred faces.
        let panorama_hash = assets
            .as_ref()
            .map(|assets| {
                let faces = assets.panorama_set(&settings.panorama_set);
                background::source_hash(&faces.faces)
            })
            .unwrap_or(0);
        let blur_cache_dir = options.assets_root.join("blur-cache");
        // Drop stale blur files before the first frame: the folder grew to 1.5 GB
        // from one 30 MB file per window size, FOV and blur level.
        background::prune_cache(&blur_cache_dir, background::BLUR_CACHE_FILES);
        // `--cursor` seeds the pointer so captures can show hover/focus states.
        let cursor = (options.cursor.0 as f64, options.cursor.1 as f64);
        // Captures must be deterministic: ignore the real pointer's position and
        // any focus-click the window manager synthesises.
        let cursor_locked = options_capture || options.cursor != (-1, -1);
        Self {
            assets,
            options,
            title,
            window: None,
            renderer: None,
            backend: BackendKind::Auto,
            cursor,
            // An explicit --cursor is used for captures: keep it pinned when the
            // window reports CursorLeft before the real pointer has entered.
            cursor_locked,
            cursor_icon: CursorIcon::Default,
            last_frame: Instant::now(),
            next_frame: Instant::now(),
            frames: 0,
            freeze: options_capture,
            stats: FrameStats::new(),
            memory: MemoryStats::new(),
            settings,
            settings_path,
            screens,
            missing_screen,
            missing_body,
            language: LanguageState::default(),
            sound_screen: SoundState::default(),
            singleplayer: worlds::SelectWorldState::default(),
            multiplayer: worlds::MultiplayerState::default(),
            create_world,
            customize: customize.clone(),
            customize_kind,
            game_rules: worlds::GameRulesState::default(),
            experiments: worlds::ExperimentsState::default(),
            data_packs: worlds::DataPacksState::default(),
            presets: {
                let mut presets = worlds::PresetsState::default();
                presets.export = worlds::customize_export(&customize);
                presets
            },
            warning_checked: false,
            video,
            menu_focus: initial_focus,
            // Slider captured by the left mouse button for the current drag.
            drag_slider: None,
            shift: false,
            mouse_down: false,
            bench_samples: Vec::new(),
            bench_start: Instant::now(),
            trim_at: None,
            panorama: RefCell::new(None),
            blurred: None,
            blurred_key: None,
            blurred_rx: None,
            blurred_job: None,
            precompute_started: false,
            last_resize: Instant::now(),
            panorama_hash,
            blur_cache_dir,
            blur_cache: HashMap::new(),
            blur_checked: HashSet::new(),
            frame: None,
            pack_screen: PackScreenState::default(),
            accounts,
            mcr: {
                let mut mcr = crate::gui::config::State::default();
                mcr.mode = if wants_accounts {
                    Mode::Choose
                } else {
                    Mode::List
                };
                mcr
            },
            boot_error: None,
            sound: None,
        }
    }

    fn assets(&self) -> &Assets {
        self.assets
            .as_ref()
            .expect(ASSETS_LOADED)
    }

    fn assets_mut(&mut self) -> &mut Assets {
        self.assets
            .as_mut()
            .expect(ASSETS_LOADED)
    }

    fn title(&self) -> &TitleScreen {
        self.title.as_ref().expect("the title screen is loaded")
    }

    fn title_mut(&mut self) -> &mut TitleScreen {
        self.title.as_mut().expect("the title screen is loaded")
    }
}

const ASSETS_LOADED: &str = "the asset set is loaded before any game screen draws";

struct App {
    /// `None` during the first-launch download, until the tree is complete.
    assets: Option<Assets>,
    options: Options,
    title: Option<TitleScreen>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// Backend the renderer is actually running. A switch replaces the
    /// renderer in this process, so the window, the assets and anything the
    /// process holds (connections included) stay alive.
    backend: BackendKind,
    cursor: (f64, f64),
    cursor_locked: bool,
    /// Last cursor installed on the window; avoids redundant platform calls.
    cursor_icon: CursorIcon,
    last_frame: Instant,
    /// Fixed-rate deadline for the next frame. Unlike deriving it from the
    /// previous frame's actual start, late wakes catch up instead of lowering
    /// the sustained rate forever.
    next_frame: Instant,
    frames: u32,
    freeze: bool,
    stats: FrameStats,
    /// Resident memory for the `--debug` chart, sampled once per second.
    memory: MemoryStats,
    settings: Settings,
    settings_path: PathBuf,
    screens: Vec<ScreenId>,
    /// Title of the current `ScreenId::Missing` page.
    missing_screen: String,
    /// Body line under that title, which differs for the pages whose lack of
    /// support has a better explanation than "not implemented".
    missing_body: String,
    language: LanguageState,
    /// Scroll of the Music & Sounds list; reset each time the page opens.
    sound_screen: SoundState,
    /// Scroll of the Select World list. The list stays empty until this
    /// renderer can read saved levels, exactly like a first launch.
    singleplayer: worlds::SelectWorldState,
    /// Scroll of the Play Multiplayer list, likewise empty for now.
    multiplayer: worlds::MultiplayerState,
    /// Tab and values of the Create New World form.
    create_world: worlds::CreateWorldState,
    /// Superflat layers and single-biome choice of the Customize page, and
    /// which of the two editors the world type opened.
    customize: worlds::CustomizeState,
    customize_kind: worlds::CustomizeKind,
    /// Values of the Game Rules and Experiments pages.
    game_rules: worlds::GameRulesState,
    experiments: worlds::ExperimentsState,
    /// Search and scroll of the data-pack page.
    data_packs: worlds::DataPacksState,
    /// `PresetFlatWorldScreen`'s selection and export text.
    presets: worlds::PresetsState,
    /// "Do not show this screen again" on the third-party play warning. It is
    /// local to the dialog and only written to `options.txt` on Proceed.
    warning_checked: bool,
    mouse_down: bool,
    bench_samples: Vec<f32>,
    bench_start: Instant,
    /// Hover-style highlight for the widget clicked last in a menu. Tab and
    /// Enter operate on this widget; a single `Option` guarantees that only
    /// one last-used control is highlighted.
    menu_focus: Option<u32>,
    /// Slider captured by the left mouse button. Once set, movement updates it
    /// even when the pointer is outside the slider's rectangle.
    drag_slider: Option<u32>,
    /// Shift state for Shift+Tab traversal.
    shift: bool,
    /// Staged Video Settings: nothing is written until Apply/Done.
    video: VideoState,
    /// When to hand freed heap back to the OS (a moment after a pack change,
    /// once the dropped textures have actually been freed).
    trim_at: Option<Instant>,
    /// Panorama set the renderer is drawing from, together with its name. The
    /// frames the draw path uses, so it never locks the asset cache.
    panorama: RefCell<Option<(String, u64, Arc<PanoramaFaces>)>>,
    /// Full-resolution blurred cubemap used behind menu screens. It is
    /// generated once per blur/FOV/size and then rotated by the GPU.
    blurred: Option<Arc<PanoramaFaces>>,
    /// Parameters the current blurred cubemap was generated for.
    blurred_key: Option<BlurKey>,
    /// A cubemap blur running on a worker thread. Rendering never waits for
    /// it: the matching cached cubemap is drawn, otherwise the sharp panorama.
    blurred_rx: Option<std::sync::mpsc::Receiver<(BlurKey, Arc<PanoramaFaces>)>>,
    blurred_job: Option<BlurKey>,
    /// Start the title-screen warm-up only once the real window size is known.
    precompute_started: bool,
    /// Do not start expensive blur work while the window manager is still
    /// settling the initial size or a resize is in progress.
    last_resize: Instant,
    /// Fingerprint of the source panorama pixels, part of every cache key.
    panorama_hash: u64,
    /// Completed results for every blur/FOV/window-size combination used in
    /// this session, so reopening a screen does not recompute it.
    blur_cache: HashMap<BlurKey, Arc<PanoramaFaces>>,
    /// Keys whose disk cache entry has already been probed.
    blur_checked: HashSet<BlurKey>,
    /// Persistent cache directory, beside `options.txt`.
    blur_cache_dir: PathBuf,
    /// Draw list of the previous frame, taken out while drawing and put back
    /// at the end so its quad buffers can be reused.
    frame: Option<Frame>,
    /// Scroll offsets of the resource pack lists.
    pack_screen: PackScreenState,
    /// Stored Microsoft accounts (encrypted on disk).
    accounts: crate::accounts::Accounts,
    /// State of the MCRender settings page: tab, sign-in, asset download.
    mcr: crate::gui::config::State,
    /// Why the boot download or `Assets::load` failed; shown on the boot
    /// screen with a retry hint.
    boot_error: Option<String>,
    /// The sound engine, once a window and an asset tree exist. Screenshot
    /// and capture runs keep it `None`, so they decode and play nothing.
    sound: Option<Engine>,
}

type BlurKey = (u32, u32, i32, i32, u64);

struct VideoState {
    tab: usize,
    pending: Settings,
}

impl VideoState {
    fn new(settings: &Settings) -> Self {
        Self {
            tab: 0,
            pending: settings.clone(),
        }
    }
}

impl App {
    fn ui(&self) -> Ui {
        let size = self
            .window
            .as_ref()
            .map(|w| w.inner_size())
            .unwrap_or(PhysicalSize::new(self.options.width, self.options.height));
        Ui::new(
            size.width.max(1),
            size.height.max(1),
            self.settings.gui_scale,
        )
    }

    fn mouse_gui(&self, ui: Ui) -> (i32, i32) {
        (
            (self.cursor.0 / ui.scale as f64).floor() as i32,
            (self.cursor.1 / ui.scale as f64).floor() as i32,
        )
    }

    /// Widgets of a menu screen, including the staged Video Settings so cursor
    /// and hit testing agree with what is currently drawn.
    fn screen_widgets(&self, ui: Ui, screen: ScreenId) -> Widgets {
        match screen {
            ScreenId::Options => menu::options_widgets(self.assets.as_ref().expect(ASSETS_LOADED), ui, &self.settings),
            ScreenId::Sound => menu::sound_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                &self.sound_screen,
            ),
            ScreenId::Video => {
                menu::video_widgets(self.assets.as_ref().expect(ASSETS_LOADED), ui, &self.video.pending, self.video.tab)
            }
            ScreenId::Accessibility => {
                menu::accessibility_widgets(self.assets.as_ref().expect(ASSETS_LOADED), ui, &self.settings)
            }
            ScreenId::Singleplayer | ScreenId::Multiplayer => Widgets::new(),
            ScreenId::MultiplayerWarning => worlds::warning_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                self.warning_checked,
            ),
            ScreenId::CreateWorld => worlds::create_world_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.create_world,
            ),
            ScreenId::Customize => worlds::customize_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                self.customize_kind,
                &self.customize,
            ),
            ScreenId::GameRules => worlds::game_rules_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
            ),
            ScreenId::Experiments => worlds::experiments_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
            ),
            ScreenId::DataPacks => worlds::data_packs_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
            ),
            ScreenId::Presets => worlds::presets_widgets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.presets,
            ),
            ScreenId::Language => menu::language_widgets(self.assets.as_ref().expect(ASSETS_LOADED), ui),
            ScreenId::ResourcePack => packscreen::pack_widgets(self.assets.as_ref().expect(ASSETS_LOADED), ui),
            ScreenId::McRender => crate::gui::config::widgets(
                ui,
                &self.accounts,
                &self.mcr,
                crate::assets::download::installed(&self.options.assets_root),
            ),
            ScreenId::FirstAccount => crate::gui::config::first_run_widgets(ui, &self.mcr),
            ScreenId::Missing => menu::missing_widgets(ui),
        }
    }

    fn set_cursor_icon(&mut self, icon: CursorIcon) {
        if self.cursor_icon == icon {
            return;
        }
        self.cursor_icon = icon;
        if let Some(window) = &self.window {
            window.set_cursor(icon);
        }
    }

    /// Choose the native cursor for whatever is under the pointer. Sliders get
    /// a horizontal resize cursor; every clickable control and language row
    /// gets the pointer hand.
    fn cursor_for_pointer(&self, ui: Ui) -> CursorIcon {
        // The boot screen has no clickable widgets.
        if self.assets.is_none() {
            return CursorIcon::Default;
        }
        if self.drag_slider.is_some() && self.mouse_down {
            return CursorIcon::EwResize;
        }
        let mouse = self.mouse_gui(ui);
        let Some(screen) = self.screens.last().copied() else {
            return if self.title().hovered(self.assets.as_ref().expect(ASSETS_LOADED), ui, mouse) {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            };
        };
        // `AbstractScrollArea.extractScrollbar`: the resize cursor wins while
        // the thumb is held, even once the pointer leaves the 6 px track.
        if screen == ScreenId::Language {
            if self.language.scrolling && self.mouse_down {
                return CursorIcon::NsResize;
            }
            if menu::language_scrollbar_at(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.language,
                mouse,
            ) {
                return CursorIcon::Pointer;
            }
        }
        match self.screen_widgets(ui, screen).hit(mouse) {
            Some(Hit::Slider(..)) => CursorIcon::EwResize,
            Some(Hit::Click(id))
                if (screen == ScreenId::CreateWorld
                    && matches!(
                        id,
                        worlds::CREATE_NAME_ID | worlds::CREATE_SEED_ID
                    ))
                    || (screen == ScreenId::Language && id == menu::LANGUAGE_SEARCH_ID)
                    || (screen == ScreenId::ResourcePack && id == packscreen::SEARCH_ID)
                    || (screen == ScreenId::Customize
                        && id == worlds::CUSTOMIZE_BIOME_SEARCH_ID)
                    || (screen == ScreenId::GameRules
                        && id == worlds::GAME_RULES_SEARCH_ID)
                    || (screen == ScreenId::DataPacks
                        && id == worlds::DATA_PACKS_SEARCH_ID) =>
            {
                CursorIcon::Text
            }
            Some(Hit::Click(..)) => CursorIcon::Pointer,
            None if screen == ScreenId::Language
                && menu::language_row_at(self.assets.as_ref().expect(ASSETS_LOADED), ui, &self.language, mouse).is_some() =>
            {
                CursorIcon::Pointer
            }
            None if screen == ScreenId::ResourcePack
                && packscreen::row_under_pointer(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    &self.pack_screen,
                    mouse,
                )
                .is_some() =>
            {
                CursorIcon::Pointer
            }
            None
                if screen == ScreenId::McRender
                    && crate::gui::config::row_under_pointer(
                        ui,
                        &self.accounts,
                        &self.mcr,
                        mouse,
                    ) =>
            {
                CursorIcon::Pointer
            }
            None => CursorIcon::Default,
        }
    }

    fn update_cursor(&mut self) {
        let ui = self.ui();
        let icon = self.cursor_for_pointer(ui);
        self.set_cursor_icon(icon);
    }

    /// Whether a press at `mouse` lands on a button-like control: one of the
    /// screen's buttons, tabs or cycles, a language/pack/account row, or a
    /// title-screen element. Sliders return false, matching vanilla's
    /// `AbstractSliderButton`, which does not play `ui.button.click`.
    fn click_target(&self, ui: Ui, mouse: (i32, i32)) -> bool {
        let Some(assets) = self.assets.as_ref() else {
            return false;
        };
        let Some(screen) = self.screens.last().copied() else {
            return self.title().hovered(assets, ui, mouse);
        };
        if matches!(
            self.screen_widgets(ui, screen).hit(mouse),
            Some(Hit::Click(_))
        ) {
            return true;
        }
        match screen {
            ScreenId::Language => {
                menu::language_row_at(assets, ui, &self.language, mouse).is_some()
            }
            ScreenId::ResourcePack => {
                packscreen::row_under_pointer(assets, ui, &self.pack_screen, mouse).is_some()
            }
            ScreenId::McRender => {
                crate::gui::config::row_under_pointer(ui, &self.accounts, &self.mcr, mouse)
            }
            _ => false,
        }
    }

    /// Play vanilla's `ui.button.click` at the 0.25 volume
    /// `SimpleSoundInstance.forUI` uses. Escape, tab traversal and empty
    /// clicks do not play it.
    fn play_click(&self) {
        let (Some(assets), Some(sound)) = (self.assets.as_ref(), self.sound.as_ref()) else {
            return;
        };
        sound.play(assets, "ui.button.click", Category::Master, 0.25, 1.0);
    }

    /// Follow the mixer's finish events and keep menu music playing. Every
    /// screen this renderer has is a menu, so `music.menu` starts with the
    /// title screen and carries on through Options and the other pages, as it
    /// does in vanilla.
    fn update_sound(&mut self) {
        let menu = self.assets.is_some();
        let (Some(assets), Some(sound)) = (self.assets.as_ref(), self.sound.as_mut()) else {
            return;
        };
        sound.update(assets, menu);
    }

    fn save_settings(&self) {
        if let Err(err) = self.settings.save(&self.settings_path) {
            eprintln!("[settings] {err}");
        }
    }

    /// The slider under the pointer, if any. Used to capture a drag so fast
    /// mouse movement that leaves the groove still updates the value.
    fn slider_hit(&self, ui: Ui, mouse: (i32, i32)) -> Option<u32> {
        let screen = self.screens.last().copied()?;
        let widgets = self.screen_widgets(ui, screen);
        match widgets.hit(mouse) {
            Some(Hit::Slider(id, _)) => Some(id),
            _ => None,
        }
    }

    /// Widget ids of the current screen in Tab order.
    fn focus_ids(&self, ui: Ui) -> Vec<u32> {
        match self.screens.last().copied() {
            Some(screen) => self.screen_widgets(ui, screen).ids(),
            None => Vec::new(),
        }
    }

    /// Tab / Shift+Tab. With no last-used widget, Tab starts at the first one
    /// and Shift+Tab at the last, matching vanilla traversal.
    fn cycle_menu_focus(&mut self, ui: Ui, forward: bool) {
        let ids = self.focus_ids(ui);
        if ids.is_empty() {
            return;
        }
        let current = self
            .menu_focus
            .and_then(|id| ids.iter().position(|entry| *entry == id));
        let next = match current {
            Some(index) if forward => (index + 1) % ids.len(),
            Some(index) => (index + ids.len() - 1) % ids.len(),
            None if forward => 0,
            None => ids.len() - 1,
        };
        self.menu_focus = Some(ids[next]);
    }

    /// Enter / Space on the last-used widget. Sliders only take focus here;
    /// buttons, cycles and tabs behave exactly like a click on their centre.
    fn activate(&mut self, event_loop: &ActiveEventLoop) {
        if self.screens.is_empty() {
            self.play_click();
            if let Some(action) = self.title_mut().activate_focus() {
                self.apply_title_action(action, event_loop);
            }
            return;
        }
        let ui = self.ui();
        let Some(screen) = self.screens.last().copied() else {
            return;
        };
        let widgets = self.screen_widgets(ui, screen);
        let id = self
            .menu_focus
            .or_else(|| widgets.ids().first().copied());
        let Some(id) = id else {
            return;
        };
        self.menu_focus = Some(id);
        if widgets.is_slider(id) {
            return;
        }
        self.play_click();
        let Some(mouse) = widgets.center(id) else {
            return;
        };
        let action = match screen {
            ScreenId::Singleplayer => worlds::click_select_world(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.menu_focus,
            ),
            ScreenId::Multiplayer => worlds::click_multiplayer(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.menu_focus,
            ),
            ScreenId::MultiplayerWarning => worlds::click_multiplayer_warning(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.warning_checked,
                &mut self.menu_focus,
            ),
            ScreenId::CreateWorld => worlds::click_create_world(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.create_world,
                &mut self.menu_focus,
            ),
            ScreenId::Customize => worlds::click_customize(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                self.customize_kind,
                &mut self.customize,
                &mut self.menu_focus,
            ),
            ScreenId::GameRules => worlds::click_game_rules(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.game_rules,
                &mut self.menu_focus,
            ),
            ScreenId::Experiments => worlds::click_experiments(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.experiments,
                &mut self.menu_focus,
            ),
            ScreenId::DataPacks => worlds::click_data_packs(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.data_packs,
                &mut self.menu_focus,
            ),
            ScreenId::Presets => worlds::click_presets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.presets,
                &mut self.customize,
                &mut self.menu_focus,
            ),
            ScreenId::Options => menu::click_options(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                mouse,
                &mut self.menu_focus,
            ),
            ScreenId::Video => menu::click_video(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.video.pending,
                self.video.tab,
                &mut self.menu_focus,
            ),
            ScreenId::Accessibility => menu::click_accessibility(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                mouse,
                &mut self.menu_focus,
            ),
            ScreenId::Sound => menu::click_sound(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                mouse,
                &mut self.menu_focus,
                &self.sound_screen,
            ),
            ScreenId::Language => menu::click_language(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.language,
                &mut self.menu_focus,
            ),
            ScreenId::ResourcePack => packscreen::click_packs(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.pack_screen,
                &mut self.menu_focus,
            ),
            ScreenId::McRender => crate::gui::config::click(
                ui,
                mouse,
                &self.accounts,
                &self.mcr,
                crate::assets::download::installed(&self.options.assets_root),
                &mut self.menu_focus,
            ),
            ScreenId::FirstAccount => {
                crate::gui::config::click_first_run(ui, mouse, &self.mcr, &mut self.menu_focus)
            }
            ScreenId::Missing => menu::click_missing(ui, mouse, &mut self.menu_focus),
        };
        self.apply(action, event_loop);
    }

    /// Left/right on the last-selected widget when it is a slider. The action
    /// uses the same per-control steps as the labels, and Options/Accessibility
    /// write immediately just like their mouse controls.
    fn adjust_focused_slider(&mut self, direction: i32, event_loop: &ActiveEventLoop) {
        let ui = self.ui();
        let Some(screen) = self.screens.last().copied() else {
            return;
        };
        let Some(id) = self.menu_focus else {
            return;
        };
        if !self.screen_widgets(ui, screen).is_slider(id) {
            return;
        }
        let action = match screen {
            ScreenId::Video => menu::adjust_slider(
                &self.video.pending,
                screen,
                id,
                direction,
                self.video.tab,
            ),
            _ => menu::adjust_slider(&self.settings, screen, id, direction, self.video.tab),
        };
        if action == MenuAction::None {
            return;
        }
        self.apply(action, event_loop);
        if matches!(
            screen,
            ScreenId::Options | ScreenId::Accessibility | ScreenId::Sound
        ) {
            self.save_settings();
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn apply_title_action(&mut self, action: Action, event_loop: &ActiveEventLoop) {
        let action = match action {
            Action::Options => MenuAction::Push(ScreenId::Options),
            Action::Language => MenuAction::Push(ScreenId::Language),
            Action::Accessibility => MenuAction::Push(ScreenId::Accessibility),
            Action::Quit => MenuAction::Quit,
            // No level list is read yet, so it is always empty and vanilla's
            // empty-list shortcut applies: Singleplayer opens Create New World
            // directly, and Cancel pops back to this title screen.
            Action::Singleplayer => MenuAction::Push(ScreenId::CreateWorld),
            Action::Multiplayer => {
                if self.settings.skip_multiplayer_warning {
                    MenuAction::Push(ScreenId::Multiplayer)
                } else {
                    MenuAction::Push(ScreenId::MultiplayerWarning)
                }
            }
            Action::Realms => MenuAction::MissingScreen("menu.online"),
            Action::Friends => MenuAction::MissingScreen("menu.friends"),
            Action::Credits => MenuAction::MissingScreen("options.credits_and_attribution"),
        };
        self.apply(action, event_loop);
    }

    fn render_screen(
        &mut self,
        frame: &mut Frame,
        ui: Ui,
        mouse: (i32, i32),
        fov_degrees: f32,
        background: Option<&Arc<PanoramaFaces>>,
    ) {
        if self.screens.last() == Some(&ScreenId::Language) && !self.language.recentred {
            if let Some(assets) = &self.assets {
                self.language.scroll =
                    menu::language_initial_scroll(assets, ui, &self.settings.language);
                self.language.recentred = true;
            }
        }
        let panorama = self.title().panorama();
        let focus = self.menu_focus;
        match self.screens.last().copied() {
            None => self
                .title
                .as_mut()
                .expect("the title screen is loaded")
                .render(
                    frame,
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    mouse,
                    fov_degrees,
                    !self.settings.hide_splash,
                    self.settings.monochrome_logo,
                ),
            Some(ScreenId::Options) => menu::render_options(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.settings,
                panorama,
                background,
                focus,
            ),
            Some(ScreenId::Sound) => menu::render_sound(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.settings,
                panorama,
                background,
                &self.sound_screen,
                focus,
            ),
            Some(ScreenId::Video) => menu::render_video(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.video.pending,
                self.video.tab,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Accessibility) => menu::render_accessibility(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.settings,
                panorama,
                background,
                focus,
            ),
            Some(ScreenId::Language) => menu::render_language(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.settings,
                &self.language,
                panorama,
                background,
                focus,
            ),
            Some(ScreenId::ResourcePack) => packscreen::render_packs(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                &self.pack_screen,
                focus,
            ),
            Some(ScreenId::McRender) => crate::gui::config::render(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.accounts,
                &self.mcr,
                crate::assets::download::installed(&self.options.assets_root),
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::FirstAccount) => crate::gui::config::render_first_run(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.mcr,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Singleplayer) => worlds::render_select_world(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Multiplayer) => worlds::render_multiplayer(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::MultiplayerWarning) => worlds::render_multiplayer_warning(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                self.warning_checked,
                focus,
            ),
            Some(ScreenId::CreateWorld) => worlds::render_create_world(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.create_world,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Customize) => worlds::render_customize(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                self.customize_kind,
                &self.customize,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::GameRules) => worlds::render_game_rules(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.game_rules,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Experiments) => worlds::render_experiments(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.experiments,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::DataPacks) => worlds::render_data_packs(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.data_packs,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Presets) => worlds::render_presets(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.presets,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
            Some(ScreenId::Missing) => menu::render_missing(
                frame,
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.missing_screen,
                &self.missing_body,
                panorama,
                fov_degrees,
                self.settings.menu_blur * 10,
                background,
                focus,
            ),
        }
    }

    /// Start blurring the cubemap for the current settings. Called once the
    /// first real frame has a window size, so the default 854x480 request is
    /// not blurred and cached when the window manager opens a different size.
    fn precompute_blurred(&mut self, size: PhysicalSize<u32>) {
        let name = self.settings.panorama_set.clone();
        let faces = self.panorama_for(&name);
        self.update_background(
            size,
            crate::gui::panorama::DEFAULT_FOV_DEGREES,
            self.settings.menu_blur * 10,
            &faces,
        );
    }

    /// Decoded faces for a panorama set, kept between frames: the draw path
    /// runs every frame and must not lock the asset map or clone a name.
    fn panorama_for(&self, name: &str) -> Arc<PanoramaFaces> {
        let generation = self.assets().generation;
        if let Some((cached, cached_generation, faces)) = self.panorama.borrow().as_ref() {
            if cached == name && *cached_generation == generation {
                return Arc::clone(faces);
            }
        }
        let faces = self.assets().panorama_set(name);
        *self.panorama.borrow_mut() = Some((name.to_owned(), generation, Arc::clone(&faces)));
        faces
    }

    /// Keep the full-resolution blur chain ready. The expensive work runs once
    /// per blur/FOV/size change on a worker thread; the GPU rotates the baked
    /// levels every frame at no extra CPU cost.
    fn update_background(
        &mut self,
        size: PhysicalSize<u32>,
        fov_degrees: f32,
        blur: i32,
        faces: &Arc<PanoramaFaces>,
    ) {
        // At 0-2% the menus draw the sharp panorama directly. Drop the
        // finished texture as well; keeping a 30 MB blur chain alive for a blur
        // that is no longer selected only wastes memory.
        if blur <= 2 {
            self.blurred_rx = None;
            self.blurred_job = None;
            self.blurred = None;
            self.blurred_key = None;
            return;
        }
        self.poll_background();
        let key = (
            size.width.max(1),
            size.height.max(1),
            fov_degrees.round() as i32,
            blur,
            self.panorama_hash,
        );
        if self.blurred_key != Some(key) {
            // Never keep the previous blur on screen under the new key. Draw
            // that cached result if it exists, otherwise go sharp until the
            // matching one is ready.
            if let Some(cached) = self.blur_cache.get(&key).cloned() {
                self.blurred = Some(cached);
                self.blurred_key = Some(key);
            } else {
                self.blurred = None;
                self.blurred_key = None;
            }
        }
        if self.blurred_key == Some(key) || self.blurred_job == Some(key) {
            return;
        }
        let face_width = faces.faces[0].width;
        let cache_path = background::cache_path(&self.blur_cache_dir, key);
        if self.blur_checked.insert(key) {
            if let Some(levels) = background::load_cache(&cache_path, face_width) {
                let arcs = Arc::new(PanoramaFaces {
                    faces: levels.centre.map(Arc::new),
                    half_blur: Some(levels.edge.map(Arc::new)),
                });
                self.blur_cache.insert(key, arcs.clone());
                self.trim_blur_cache(key);
                self.blurred = Some(arcs);
                self.blurred_key = Some(key);
                return;
            }
        }
        // Wait for the window manager to settle before launching a blur. The
        // initial inner size can change during the first few frames; starting
        // a 30 MB result for the provisional size only wastes CPU and cache.
        if self.last_resize.elapsed() < Duration::from_millis(150) {
            return;
        }
        // Only one worker at a time, to avoid starving the renderer. A job for
        // another key is allowed to finish; its result is cached by key.
        if self.blurred_job.is_some() {
            return;
        }
        // Release the previous chain before the worker allocates the next one:
        // two 30 MB chains plus the 32 MB equirect would triple the peak.
        self.trim_blur_cache(key);
        let faces = faces.faces.clone();
        let sigma = background::sigma_texels(blur, fov_degrees, key.0, key.1, face_width);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let levels = background::blurred_cubemap(&faces, sigma);
            let arcs: [Arc<Texture>; 6] = levels.centre.map(Arc::new);
            let edge: [Arc<Texture>; 6] = levels.edge.map(Arc::new);
            let result = Arc::new(PanoramaFaces {
                faces: arcs,
                half_blur: Some(edge),
            });
            // Publish the result before writing it to disk; the cache write
            // should not delay the frame that swaps in the new background.
            let _ = tx.send((key, result.clone()));
            let half = result.half_blur.as_ref().expect("blur chain has two levels");
            if background::save_cache(&cache_path, &result.faces, half).is_ok() {
                if let Some(dir) = cache_path.parent() {
                    background::prune_cache(dir, background::BLUR_CACHE_FILES);
                }
            }
        });
        self.blurred_rx = Some(rx);
        self.blurred_job = Some(key);
    }

    /// Keep a few completed variants for fast window-size/blur switching
    /// without letting a resize spree retain every 30 MB blur chain forever.
    fn trim_blur_cache(&mut self, keep: BlurKey) {
        // Each entry is a full-resolution blur chain (two cubemaps per entry,
        // ~30 MB of pixels), so keep only the current one. Any other variant
        // is a disk-cache read away (a few milliseconds, off the frame path).
        const LIMIT: usize = 1;
        while self.blur_cache.len() > LIMIT {
            let current = self.blurred_key;
            let running = self.blurred_job;
            let victim = self
                .blur_cache
                .keys()
                .copied()
                .find(|key| *key != keep && Some(*key) != current && Some(*key) != running);
            match victim {
                Some(key) => {
                    self.blur_cache.remove(&key);
                    // Let a later request probe the disk cache again instead
                    // of treating the evicted result as permanently missing.
                    self.blur_checked.remove(&key);
                }
                None => break,
            }
        }
    }

    /// Take a finished blurred cubemap from the worker, if there is one.
    fn poll_background(&mut self) {
        let Some(rx) = self.blurred_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok((key, blurred)) => {
                self.blur_cache.insert(key, blurred.clone());
                self.trim_blur_cache(key);
                if self.blurred_key != Some(key) {
                    self.blurred = Some(blurred);
                    self.blurred_key = Some(key);
                }
                self.blurred_job = None;
                // The worker built the chain through a full 32 MB equirect
                // intermediate; hand those pages back instead of keeping the
                // process at its build-time high-water mark.
                trim_heap();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.blurred_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.blurred_job = None;
            }
        }
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        // Finish a running account refresh or asset download. Installing the
        // first asset tree also swaps the boot screen for the title screen.
        self.pump();
        if self.assets.is_none() {
            let ui = Ui::new(size.width, size.height, self.settings.gui_scale);
            let mut frame = self
                .frame
                .take()
                .unwrap_or_else(|| Frame::new(size.width, size.height, ui.scale));
            frame.reset(size.width, size.height, ui.scale);
            let progress = self
                .mcr
                .download
                .as_ref()
                .map(|state| state.progress.clone())
                .unwrap_or_else(|| {
                    let mut progress = crate::assets::download::Progress::default();
                    progress.failed = self.boot_error.clone();
                    progress
                });
            crate::gui::loading::render(&mut frame, ui, &progress);
            self.present(frame, event_loop);
            return;
        }
        // Chain the next menu track and follow the mixer's finish events; a
        // menu never waits for audio, the next frame just asks again.
        self.update_sound();
        if !self.precompute_started && self.last_resize.elapsed() >= Duration::from_millis(150) {
            self.precompute_started = true;
            self.precompute_blurred(size);
        }

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f64()
            .min(0.1);
        self.last_frame = now;
        if self.settings.debug {
            self.stats.push(dt as f32);
            self.memory.sample();
        }
        if self.options.bench > 0.0 {
            self.bench_samples.push(dt as f32);
        }
        // The Video page previews its staged panorama set and speed before
        // Apply; FOV and blur live on Options/Accessibility and are
        // committed immediately.
        let video_open = self.screens.last().copied() == Some(ScreenId::Video);
        let speed = if video_open {
            self.video.pending.panorama_speed
        } else {
            self.settings.panorama_speed
        };
        let set_name = if video_open {
            self.video.pending.panorama_set.as_str()
        } else {
            self.settings.panorama_set.as_str()
        };
        let panorama = self.panorama_for(set_name);
        // Keep the title/menu panorama on the previewed set, not just the
        // committed one, so the Panorama tab previews its choice live (also
        // when 0% blur draws the sharp panorama directly). A changed set also
        // needs a new source hash, or the blur cache could return faces from
        // the previous panorama set under the same key.
        if !Arc::ptr_eq(&self.title().panorama().faces, &panorama) {
            self.panorama_hash = background::source_hash(&panorama.faces);
            self.title_mut().set_faces(panorama.clone());
            self.blurred = None;
            self.blurred_key = None;
            self.blurred_rx = None;
            self.blurred_job = None;
            self.blur_cache.clear();
            self.blur_checked.clear();
        }
        self.title_mut()
            .set_speed(speed * crate::gui::panorama::YAW_SPEED);
        if !self.freeze {
            self.title_mut().update(dt);
        }

        let ui = Ui::new(size.width, size.height, self.settings.gui_scale);
        let mouse = self.mouse_gui(ui);
        if !self.screens.is_empty() {
            self.update_background(
                size,
                crate::gui::panorama::DEFAULT_FOV_DEGREES,
                self.settings.menu_blur * 10,
                &panorama,
            );
        }

        // Only hand the renderer a blurred cubemap whose key matches the
        // current blur/FOV/window/source; otherwise use the sharp panorama.
        let blur = self.settings.menu_blur * 10;
        let background_key = (
            size.width.max(1),
            size.height.max(1),
            crate::gui::panorama::DEFAULT_FOV_DEGREES as i32,
            blur,
            self.panorama_hash,
        );
        let background = if blur > 2 && self.blurred_key == Some(background_key) {
            self.blurred.clone()
        } else {
            None
        };
        // Reuse the previous frame's draw list and quad buffers; a menu frame
        // flushes a batch at every clip change, and recycling those vectors
        // keeps the steady-state loop allocation-free.
        let mut frame = self
            .frame
            .take()
            .unwrap_or_else(|| Frame::new(size.width, size.height, ui.scale));
        frame.reset(size.width, size.height, ui.scale);
        self.render_screen(
            &mut frame,
            ui,
            mouse,
            crate::gui::panorama::DEFAULT_FOV_DEGREES,
            background.as_ref(),
        );
        if self.settings.debug {
            let mut painter = Painter::new(&mut frame);
            debug::draw(
                &mut painter,
                self.assets.as_ref().expect(ASSETS_LOADED),
                &self.stats,
                &self.memory,
                ui.width,
            );
        }

        self.present(frame, event_loop);
    }

    /// Submit a finished draw list, run the capture/bench exit conditions and
    /// recycle the frame. Shared by the boot screen and the game screens.
    fn present(&mut self, frame: Frame, event_loop: &ActiveEventLoop) {
        let window = self.window.clone();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        // Only the 60th frame is read back; doing it every frame stalls the
        // GPU pipeline and was the main cause of low OpenGL frame rates.
        if self.options.capture.is_some() && self.frames + 1 == 60 {
            renderer.begin_capture();
        }
        if let Err(err) = renderer.render(&frame) {
            eprintln!("[render] {err}");
        }
        // One present per drawn frame, exactly like an OpenGL swap. How long a
        // present takes is the backend's business: Metal's compositor hands out
        // one drawable per refresh, so the wgpu backend blits on its own thread
        // and returns here without waiting. Presenting on a hand-rolled
        // schedule instead only moves that wait off the refresh: presents that
        // miss the commit window leave the compositor showing the same frame
        // twice and then jumping, which is visible as judder.
        if let Some(window) = &window {
            window.pre_present_notify();
        }
        if let Err(err) = renderer.present() {
            eprintln!("[render] {err}");
        }

        self.frames += 1;
        if self.options.bench > 0.0
            && self.bench_start.elapsed().as_secs_f64() >= self.options.bench
        {
            print_bench(&self.bench_samples);
            event_loop.exit();
        }
        if self.frames == 60 {
            if let Some(path) = self.options.capture.clone() {
                match renderer.take_capture() {
                    Some(pixels) => match crate::canvas::save_pixels_png(
                        &path,
                        frame.width,
                        frame.height,
                        &pixels,
                    ) {
                        Ok(()) => println!("captured {}", path.display()),
                        Err(err) => eprintln!("capture failed: {err}"),
                    },
                    None => eprintln!("this backend cannot capture window frames"),
                }
                event_loop.exit();
            }
        }
        self.frame = Some(frame);
    }

    /// Drain the sign-in / refresh and asset-download workers.
    fn pump(&mut self) {
        let root = self.options.assets_root.clone();
        let signed_in = self.mcr.poll_auth(&root, &mut self.accounts);
        if signed_in && self.screens.last().copied() == Some(ScreenId::FirstAccount) {
            // Signed in from the first-launch chooser: the menu is next.
            self.screens.pop();
            self.menu_focus = None;
        }
        let Some(finished) = self.mcr.poll_download() else {
            return;
        };
        if finished.finished {
            if self.assets.is_none() {
                self.install_assets();
            } else {
                self.replace_assets();
            }
        } else if self.assets.is_none() {
            self.boot_error = finished.failed;
        } else {
            self.mcr.last_error = finished.failed;
        }
    }

    /// Load the asset tree that the boot downloader just completed.
    fn install_assets(&mut self) {
        match crate::load_game(
            &self.options.assets_root,
            &mut self.settings,
            self.options.splash,
            self.options.time,
        ) {
            Ok((assets, title)) => {
                self.boot_error = None;
                self.apply_assets(assets, title);
                // The downloads are in but nothing identifies the player yet:
                // offer offline mode or a Microsoft sign-in before the menu.
                if self.accounts.list.is_empty() {
                    self.mcr.mode = Mode::Choose;
                    self.menu_focus = None;
                    self.screens.push(ScreenId::FirstAccount);
                }
            }
            Err(err) => {
                eprintln!("[assets] {err}");
                self.boot_error = Some(err);
            }
        }
    }

    /// Reload everything after a re-download, keeping the current window and
    /// renderer.
    fn replace_assets(&mut self) {
        match crate::load_game(
            &self.options.assets_root,
            &mut self.settings,
            self.options.splash,
            self.options.time,
        ) {
            Ok((assets, title)) => {
                self.mcr.last_error = None;
                self.apply_assets(assets, title);
            }
            Err(err) => {
                eprintln!("[assets] {err}");
                self.mcr.last_error = Some(err);
            }
        }
    }

    /// Swap in a freshly loaded asset set. Every decoded texture, panorama and
    /// blur chain belonged to the old tree, so all of them are dropped and the
    /// GPU copies purged.
    fn apply_assets(&mut self, assets: Assets, title: TitleScreen) {
        self.panorama_hash = {
            let faces = assets.panorama_set(&self.settings.panorama_set);
            background::source_hash(&faces.faces)
        };
        self.panorama.replace(None);
        self.blurred = None;
        self.blurred_key = None;
        self.blurred_rx = None;
        self.blurred_job = None;
        self.blur_cache.clear();
        self.blur_checked.clear();
        self.precompute_started = false;
        self.assets = Some(assets);
        self.title = Some(title);
        self.release_gpu_textures();
        self.next_frame = Instant::now();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn save_accounts(&self) {
        if let Err(err) = self.accounts.save(&self.options.assets_root) {
            eprintln!("[accounts] {err}");
        }
    }

    fn retry_boot(&mut self) {
        self.boot_error = None;
        let root = self.options.assets_root.clone();
        // Force a repair: a missing or half-written file is why the previous
        // attempt failed, and those files would otherwise be skipped.
        self.mcr.start_download(&root, true);
    }

    fn click(&mut self, event_loop: &ActiveEventLoop) {
        let ui = self.ui();
        let mouse = self.mouse_gui(ui);
        let screen = self.screens.last().copied();
        // Vanilla's `PressableWidget.playDownSound`: a press on a button, tab,
        // cycle or list row plays `ui.button.click`; a press on a slider is
        // silent (`AbstractSliderButton` does not override it).
        if self.click_target(ui, mouse) {
            self.play_click();
        }
        let slider = self.slider_hit(ui, mouse);
        let action = match screen {
            Some(ScreenId::Options) => {
                menu::click_options(self.assets.as_ref().expect(ASSETS_LOADED), ui, &self.settings, mouse, &mut self.menu_focus)
            }
            Some(ScreenId::Video) => menu::click_video(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.video.pending,
                self.video.tab,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Language) => menu::click_language(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.language,
                &mut self.menu_focus,
            ),
            Some(ScreenId::ResourcePack) => packscreen::click_packs(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &self.pack_screen,
                &mut self.menu_focus,
            ),
            Some(ScreenId::McRender) => crate::gui::config::click(
                ui,
                mouse,
                &self.accounts,
                &self.mcr,
                crate::assets::download::installed(&self.options.assets_root),
                &mut self.menu_focus,
            ),
            Some(ScreenId::FirstAccount) => {
                crate::gui::config::click_first_run(ui, mouse, &self.mcr, &mut self.menu_focus)
            }
            Some(ScreenId::Singleplayer) => worlds::click_select_world(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Multiplayer) => worlds::click_multiplayer(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.menu_focus,
            ),
            Some(ScreenId::MultiplayerWarning) => worlds::click_multiplayer_warning(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.warning_checked,
                &mut self.menu_focus,
            ),
            Some(ScreenId::CreateWorld) => worlds::click_create_world(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.create_world,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Customize) => worlds::click_customize(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                self.customize_kind,
                &mut self.customize,
                &mut self.menu_focus,
            ),
            Some(ScreenId::GameRules) => worlds::click_game_rules(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.game_rules,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Experiments) => worlds::click_experiments(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.experiments,
                &mut self.menu_focus,
            ),
            Some(ScreenId::DataPacks) => worlds::click_data_packs(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.data_packs,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Presets) => worlds::click_presets(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                mouse,
                &mut self.presets,
                &mut self.customize,
                &mut self.menu_focus,
            ),
            Some(ScreenId::Missing) => {
                menu::click_missing(ui, mouse, &mut self.menu_focus)
            }
            Some(ScreenId::Sound) => menu::click_sound(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                mouse,
                &mut self.menu_focus,
                &self.sound_screen,
            ),
            Some(ScreenId::Accessibility) => menu::click_accessibility(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &self.settings,
                mouse,
                &mut self.menu_focus,
            ),
            None => {
                let action = {
                    let title = self.title.as_mut().expect("the title screen is loaded");
                    title.hit(self.assets.as_ref().expect(ASSETS_LOADED), ui, mouse)
                };
                if let Some(action) = action {
                    self.apply_title_action(action, event_loop);
                }
                return;
            }
        };
        self.apply(action, event_loop);
        // Only capture a drag when the press itself landed on a slider; an
        // empty click must not turn a previously focused slider into one.
        if screen.is_some() && self.screens.last().copied() == screen {
            self.drag_slider = slider;
        }
    }

    fn drag(&mut self, event_loop: &ActiveEventLoop) {
        if !self.mouse_down {
            return;
        }
        let Some(screen) = self.screens.last().copied() else {
            return;
        };
        let ui = self.ui();
        let mouse = self.mouse_gui(ui);
        // A held list scrollbar is not a slider drag, so both are handled
        // before the slider capture check.
        if screen == ScreenId::Language && self.language.scrolling {
            menu::drag_language(
                self.assets.as_ref().expect(ASSETS_LOADED),
                ui,
                &mut self.language,
                mouse.1 as f64,
            );
            return;
        }
        // Every list scrollbar is draggable; each of these no-ops unless its
        // thumb is the one that was pressed.
        let assets = self.assets.as_ref().expect(ASSETS_LOADED);
        match screen {
            ScreenId::Customize => worlds::drag_customize(
                assets,
                ui,
                self.customize_kind,
                &mut self.customize,
                mouse.1 as f64,
            ),
            ScreenId::Presets => worlds::drag_presets(ui, &mut self.presets, mouse.1 as f64),
            ScreenId::GameRules => {
                worlds::drag_game_rules(assets, ui, &mut self.game_rules, mouse.1 as f64)
            }
            ScreenId::Experiments => {
                worlds::drag_experiments(assets, ui, &mut self.experiments, mouse.1 as f64)
            }
            ScreenId::DataPacks => {
                worlds::drag_data_packs(assets, ui, &mut self.data_packs, mouse.1 as f64)
            }
            _ => {}
        }
        let Some(id) = self.drag_slider else {
            return;
        };
        let settings = match screen {
            ScreenId::Video => &self.video.pending,
            _ => &self.settings,
        };
        let action = menu::drag_slider(
            self.assets.as_ref().expect(ASSETS_LOADED),
            ui,
            settings,
            screen,
            id,
            mouse.0,
            self.video.tab,
            &self.sound_screen,
        );
        if action != MenuAction::None {
            self.apply(action, event_loop);
        }
    }

    fn apply(&mut self, action: MenuAction, event_loop: &ActiveEventLoop) {
        match action {
            MenuAction::None => {}
            MenuAction::MissingScreen(key) => {
                self.missing_screen = self.assets().text(key);
                self.missing_body = if key == "menu.online" {
                    "MCRender has no Realms support.".to_owned()
                } else {
                    "This screen is not implemented yet.".to_owned()
                };
                self.menu_focus = None;
                self.drag_slider = None;
                // Only one last-used control exists across the app: the title
                // button that opened this screen stops being highlighted.
                self.title_mut().clear_focus();
                self.screens.push(ScreenId::Missing);
            }
            MenuAction::Push(screen) => self.open_screen(screen),
            MenuAction::ProceedMultiplayer(remember) => {
                if remember {
                    self.settings.skip_multiplayer_warning = true;
                    self.save_settings();
                }
                self.screens.pop();
                self.open_screen(ScreenId::Multiplayer);
            }
            MenuAction::Pop => {
                if self.screens.last().copied() == Some(ScreenId::McRender) {
                    // Leaving the page abandons a pending sign-in; the worker
                    // thread ends with its receiver.
                    self.mcr.auth = None;
                }
                self.menu_focus = None;
                self.drag_slider = None;
                self.screens.pop();
            }
            MenuAction::Done => {
                if self.screens.last().copied() == Some(ScreenId::Video)
                    && self.commit_video()
                {
                    self.menu_focus = None;
                    self.screens.pop();
                }
            }
            MenuAction::Apply => {
                self.commit_video();
            }
            MenuAction::Tab(tab) => {
                self.video.tab = tab.min(menu::VIDEO_TABS.len() - 1);
            }
            MenuAction::Quit => event_loop.exit(),
            MenuAction::GuiScale(value) => self.video.pending.gui_scale = value.max(0),
            MenuAction::MaxFps(value) => {
                self.video.pending.max_fps = value.clamp(10, MAX_FPS_UNLIMITED);
            }
            MenuAction::Vsync(enabled) => self.video.pending.vsync = enabled,
            MenuAction::OptionsFov(value) => {
                // Options sliders apply immediately, as in vanilla. The file is
                // written on mouse release rather than on every drag event.
                self.settings.fov = value.clamp(FOV_MIN, FOV_MAX);
            }
            MenuAction::SoundVolume(index, value) => {
                let index = index.min(Category::COUNT - 1);
                let category = Category::ALL[index];
                let value = crate::settings::round_hundredths(value, 0.0, 1.0);
                self.settings.sound_volumes[index] = value;
                if let Some(sound) = self.sound.as_mut() {
                    sound.set_volume(category, value);
                }
            }
            MenuAction::SoundDeviceNext => {
                // Vanilla lists the devices first, then "System Default".
                let devices = self
                    .sound
                    .as_ref()
                    .map(crate::audio::Engine::devices)
                    .unwrap_or_default();
                let current = devices
                    .iter()
                    .position(|device| *device == self.settings.sound_device);
                let next = match current {
                    None => devices.first().cloned().unwrap_or_default(),
                    Some(index) if index + 1 < devices.len() => devices[index + 1].clone(),
                    Some(_) => String::new(),
                };
                self.settings.sound_device = next.clone();
                if let Some(sound) = self.sound.as_mut() {
                    sound.set_device(&next);
                }
                self.save_settings();
            }
            MenuAction::ToggleSubtitles => {
                self.settings.subtitles = !self.settings.subtitles;
                self.save_settings();
            }
            MenuAction::ToggleHideSplash => {
                self.settings.hide_splash = !self.settings.hide_splash;
                self.save_settings();
            }
            MenuAction::ToggleMonochromeLogo => {
                self.settings.monochrome_logo = !self.settings.monochrome_logo;
                self.save_settings();
            }
            MenuAction::ToggleDirectionalAudio => {
                self.settings.directional_audio = !self.settings.directional_audio;
                self.save_settings();
            }
            MenuAction::CycleMusicFrequency => {
                self.settings.music_frequency = self.settings.music_frequency.next();
                self.save_settings();
            }
            MenuAction::CycleMusicToast => {
                self.settings.music_toast = self.settings.music_toast.next();
                self.save_settings();
            }
            MenuAction::PanoramaSpeed(value) => {
                self.settings.panorama_speed =
                    crate::settings::round_hundredths(value, 0.0, 1.0);
            }
            MenuAction::ToggleDebug => {
                self.settings.debug = !self.settings.debug;
                // The toggle lives on the staged Video page, whose widgets read
                // `pending`; keep the two in step so the label flips at once.
                self.video.pending.debug = self.settings.debug;
                self.save_settings();
            }
            MenuAction::MenuBlur(value) => self.settings.menu_blur = value.clamp(0, 10),
            MenuAction::ChatDelay(seconds) => {
                self.settings.chat_delay = crate::settings::round_tenths(
                    seconds,
                    0.0,
                    crate::settings::CHAT_DELAY_MAX,
                );
            }
            MenuAction::NotificationTime(seconds) => {
                self.settings.notification_time = crate::settings::round_tenths(
                    seconds,
                    crate::settings::NOTIFICATION_TIME_MIN,
                    crate::settings::NOTIFICATION_TIME_MAX,
                );
            }
            MenuAction::Backend(kind) => {
                self.video.pending.backend = kind.as_key().to_owned();
            }
            MenuAction::Language(index) => {
                let Some(language) = self.assets().lang.languages.get(index) else {
                    return;
                };
                let code = language.code.clone();
                if self.assets_mut().set_language(&code) {
                    self.settings.language = code;
                    self.save_settings();
                }
            }
            MenuAction::Scroll(direction) => {
                let ui = self.ui();
                menu::scroll_language(self.assets.as_ref().expect(ASSETS_LOADED), ui, &mut self.language, direction as f32);
            }
            MenuAction::HighContrast(enabled) => self.change_packs(|packs| {
                if enabled {
                    packs.enable(crate::assets::pack::HIGH_CONTRAST_ID);
                } else {
                    packs.disable(crate::assets::pack::HIGH_CONTRAST_ID);
                }
            }),
            MenuAction::PackEnable(id) => self.change_packs(|packs| packs.enable(&id)),
            MenuAction::PackDisable(id) => self.change_packs(|packs| packs.disable(&id)),
            MenuAction::PackMove(id, up) => self.change_packs(|packs| packs.shift(&id, up)),
            MenuAction::OpenPackFolder => self.open_pack_folder(),
            MenuAction::McTab(tab) => {
                self.mcr.tab = tab.min(crate::gui::config::TABS.len() - 1);
                self.mcr.mode = Mode::List;
            }
            MenuAction::McPlayAccount(index) => self.play_account(index),
            MenuAction::McMoveAccount(index, up) => {
                if self.accounts.move_account(index, up) {
                    self.save_accounts();
                }
            }
            MenuAction::McRemoveAccountAt(index) => {
                if index < self.accounts.list.len() {
                    self.accounts.remove(index);
                    let ui = self.ui();
                    crate::gui::config::clamp_scroll(ui, &self.accounts, &mut self.mcr);
                    self.save_accounts();
                }
            }
            MenuAction::McAddAccount => {
                self.mcr.mode = Mode::Choose;
                self.mcr.last_error = None;
                self.mcr.username.clear();
            }
            MenuAction::McChooseOffline => {
                self.mcr.mode = Mode::Offline;
                self.mcr.last_error = None;
            }
            MenuAction::McChooseMicrosoft => {
                self.mcr.last_error = None;
                self.mcr.start_login();
            }
            MenuAction::McCreateOffline => self.create_offline(),
            MenuAction::McAuthBack => {
                // A renewal started from Play belongs to the account list; a
                // sign-in belongs to the offline-or-Microsoft chooser.
                let renewing = self.mcr.auth.as_ref().is_some_and(|auth| auth.renewing);
                self.mcr.auth = None;
                match self.mcr.mode {
                    Mode::Microsoft if renewing => self.mcr.mode = Mode::List,
                    Mode::Offline | Mode::Microsoft => self.mcr.mode = Mode::Choose,
                    _ => {
                        // The first-launch chooser cannot be left without an
                        // account; on the MCRender page Back returns to the
                        // account list.
                        if self.screens.last().copied() != Some(ScreenId::FirstAccount) {
                            self.mcr.mode = Mode::List;
                        }
                    }
                }
            }
            MenuAction::McOpenBrowser => {
                if let Some(url) = self.mcr.auth.as_ref().and_then(|auth| auth.url.clone()) {
                    open_url(&url);
                }
            }
            MenuAction::McRedownload => {
                let root = self.options.assets_root.clone();
                self.mcr.last_error = None;
                self.mcr.start_download(&root, true);
            }
            MenuAction::Placeholder(key) => {
                println!("[menu] {key} (control not implemented yet)");
            }
        }
    }

    /// Open a menu page, resetting the state that belongs to it. Vanilla's
    /// `init` is what clears the last-used highlight and focuses the search
    /// boxes, so both happen here.
    fn open_screen(&mut self, screen: ScreenId) {
        if screen == ScreenId::Video {
            self.video = VideoState::new(&self.settings);
        }
        if screen == ScreenId::McRender {
            self.mcr.mode = Mode::List;
            self.mcr.scroll = 0;
            self.mcr.refresh_expired(&self.accounts);
        }
        if screen == ScreenId::Sound {
            self.sound_screen = SoundState::default();
        }
        if screen == ScreenId::CreateWorld {
            self.create_world = worlds::CreateWorldState::default();
        }
        if screen == ScreenId::Customize {
            // `CreateWorldScreen.openPresetEditor`: the world type decides
            // which editor opens, so the kind is captured here instead of
            // being re-derived on every frame.
            self.customize = worlds::CustomizeState::default();
            self.customize_kind = worlds::customize_kind(self.create_world.world_type)
                .unwrap_or(worlds::CustomizeKind::Flat);
            if self.customize_kind == worlds::CustomizeKind::SingleBiome {
                // `CreateBuffetWorldScreen.init` selects the generator's biome,
                // and `setSelected` scrolls it into view.
                self.customize.biome_scroll = worlds::initial_biome_scroll(self.ui());
            }
        }
        if screen == ScreenId::GameRules {
            self.game_rules = worlds::GameRulesState::default();
        }
        if screen == ScreenId::Experiments {
            self.experiments = worlds::ExperimentsState::default();
        }
        if screen == ScreenId::DataPacks {
            self.data_packs = worlds::DataPacksState::default();
        }
        if screen == ScreenId::Presets {
            self.presets = worlds::PresetsState::default();
            self.presets.export = worlds::customize_export(&self.customize);
        }
        if screen == ScreenId::Language {
            self.language = LanguageState::default();
        }
        if screen == ScreenId::MultiplayerWarning {
            self.warning_checked = false;
        }
        self.menu_focus = match screen {
            // `LanguageSelectScreen` and `PackSelectionScreen` call
            // `setInitialFocus(search)`, so the box owns the keyboard until
            // the player clicks or tabs to another control.
            ScreenId::Language => Some(menu::LANGUAGE_SEARCH_ID),
            ScreenId::ResourcePack => Some(packscreen::SEARCH_ID),
            // `CreateWorldScreen.init` focuses the world-name box: typing
            // right after opening the page names the world.
            ScreenId::CreateWorld => Some(worlds::CREATE_NAME_ID),
            // The buffet editor, game rules and data packs all focus their
            // search box in `init`; the flat editor has none.
            ScreenId::Customize if self.customize_kind == worlds::CustomizeKind::SingleBiome => {
                Some(worlds::CUSTOMIZE_BIOME_SEARCH_ID)
            }
            ScreenId::GameRules => Some(worlds::GAME_RULES_SEARCH_ID),
            ScreenId::DataPacks => Some(worlds::DATA_PACKS_SEARCH_ID),
            _ => None,
        };
        self.drag_slider = None;
        self.title_mut().clear_focus();
        self.screens.push(screen);
    }

    /// True while a Create New World text field owns the keyboard.
    fn typing_create_world(&self) -> bool {
        matches!(self.screens.last(), Some(ScreenId::CreateWorld))
            && matches!(
                self.menu_focus,
                Some(worlds::CREATE_NAME_ID) | Some(worlds::CREATE_SEED_ID)
            )
    }

    /// `EditBox` keyboard handling for the focused Create New World field.
    /// Returns true when the field consumed the key, so typing cannot also
    /// trigger a screen shortcut.
    fn type_create_world(&mut self, event: &winit::event::KeyEvent) -> bool {
        let Some(id) = self.menu_focus else {
            return false;
        };
        let (text, cursor) = match id {
            worlds::CREATE_NAME_ID => (
                &mut self.create_world.name,
                &mut self.create_world.name_cursor,
            ),
            worlds::CREATE_SEED_ID => (
                &mut self.create_world.seed,
                &mut self.create_world.seed_cursor,
            ),
            _ => return false,
        };
        match &event.logical_key {
            Key::Named(NamedKey::Escape | NamedKey::Tab | NamedKey::F11) => false,
            Key::Named(NamedKey::Backspace) => {
                remove_before(text, cursor);
                true
            }
            Key::Named(NamedKey::Delete) => {
                remove_at(text, *cursor);
                true
            }
            Key::Named(NamedKey::ArrowLeft) => {
                *cursor = cursor.saturating_sub(1);
                true
            }
            Key::Named(NamedKey::ArrowRight) => {
                *cursor = (*cursor + 1).min(text.chars().count());
                true
            }
            Key::Named(NamedKey::Home) => {
                *cursor = 0;
                true
            }
            Key::Named(NamedKey::End) => {
                *cursor = text.chars().count();
                true
            }
            // Enter is consumed so it cannot activate the field's widget.
            Key::Named(NamedKey::Enter) => true,
            _ => {
                if let Some(input) = event.text.as_ref() {
                    for ch in input.chars().filter(|ch| !ch.is_control()) {
                        if text.chars().count() < 32 {
                            insert_at(text, cursor, ch);
                        }
                    }
                }
                true
            }
        }
    }

    /// True while a Language or Resource Packs search box owns the keyboard.
    fn typing_search(&self) -> bool {
        match self.screens.last().copied() {
            Some(ScreenId::Language) => self.menu_focus == Some(menu::LANGUAGE_SEARCH_ID),
            Some(ScreenId::ResourcePack) => self.menu_focus == Some(packscreen::SEARCH_ID),
            Some(ScreenId::Customize) => {
                self.customize_kind == worlds::CustomizeKind::SingleBiome
                    && self.menu_focus == Some(worlds::CUSTOMIZE_BIOME_SEARCH_ID)
            }
            Some(ScreenId::GameRules) => {
                self.menu_focus == Some(worlds::GAME_RULES_SEARCH_ID)
            }
            Some(ScreenId::DataPacks) => {
                self.menu_focus == Some(worlds::DATA_PACKS_SEARCH_ID)
            }
            _ => false,
        }
    }

    /// `EditBox` keyboard handling for the focused search box: the caret sits
    /// at the end of the text, and every edit refilters the list from the top.
    fn type_search(&mut self, event: &winit::event::KeyEvent) -> bool {
        let mut changed = false;
        let text = match self.screens.last().copied() {
            Some(ScreenId::Language) => &mut self.language.search,
            Some(ScreenId::ResourcePack) => &mut self.pack_screen.search,
            Some(ScreenId::Customize) => &mut self.customize.biome_search,
            Some(ScreenId::GameRules) => &mut self.game_rules.search,
            Some(ScreenId::DataPacks) => &mut self.data_packs.search,
            _ => return false,
        };
        match &event.logical_key {
            Key::Named(NamedKey::Escape | NamedKey::Tab | NamedKey::F11) => return false,
            Key::Named(NamedKey::Backspace) => {
                text.pop();
                changed = true;
            }
            // Enter is consumed so it cannot press the focused button.
            Key::Named(NamedKey::Enter) => return true,
            _ => {
                if let Some(input) = event.text.as_ref() {
                    for ch in input.chars().filter(|ch| !ch.is_control()) {
                        if text.chars().count() < 32 {
                            text.push(ch);
                            changed = true;
                        }
                    }
                }
            }
        }
        // A changed query refilters the list, which vanilla resets to the top.
        if changed {
            match self.screens.last().copied() {
                Some(ScreenId::Language) => self.language.scroll = 0.0,
                Some(ScreenId::ResourcePack) => {
                    self.pack_screen.available_scroll = 0;
                    self.pack_screen.selected_scroll = 0;
                }
                Some(ScreenId::Customize) => self.customize.biome_scroll = 0,
                Some(ScreenId::GameRules) => self.game_rules.scroll = 0,
                Some(ScreenId::DataPacks) => {
                    self.data_packs.available_scroll = 0;
                    self.data_packs.selected_scroll = 0;
                }
                _ => {}
            }
        }
        true
    }

    /// `IntegerRuleEntry`'s `EditBox`: digits and backspace, and Escape, Enter
    /// or Tab hand the keyboard back to the screen.
    fn type_game_rule(&mut self, event: &winit::event::KeyEvent) -> bool {
        match &event.logical_key {
            Key::Named(NamedKey::Escape | NamedKey::Enter | NamedKey::Tab) => {
                self.game_rules.editing = None;
                true
            }
            Key::Named(NamedKey::Backspace) => {
                worlds::type_game_rule(&mut self.game_rules, None, true);
                true
            }
            _ => {
                let Some(text) = event.text.as_ref() else {
                    return false;
                };
                worlds::type_game_rule(&mut self.game_rules, Some(text), false);
                true
            }
        }
    }

    /// True while a username field on the current screen owns the keyboard.
    fn typing_username(&self) -> bool {
        self.mcr.mode == Mode::Offline
            && matches!(
                self.screens.last().copied(),
                Some(ScreenId::McRender | ScreenId::FirstAccount)
            )
    }

    /// Feed a key to the username field. Returns true when the field consumed
    /// it, so typing a letter cannot also trigger a screen shortcut (Space
    /// would otherwise press the focused button).
    fn type_username(&mut self, event: &winit::event::KeyEvent) -> bool {
        match &event.logical_key {
            Key::Named(NamedKey::Escape | NamedKey::Tab | NamedKey::F11) => false,
            Key::Named(NamedKey::Backspace) => {
                self.mcr.username.backspace();
                true
            }
            Key::Named(NamedKey::Enter) => {
                self.create_offline();
                true
            }
            _ => {
                if let Some(text) = event.text.as_ref() {
                    for ch in text.chars() {
                        self.mcr.username.push(ch);
                    }
                }
                true
            }
        }
    }

    /// Create the offline account named in the username field: no token, and
    /// the UUID Java derives from the name, like an offline launcher.
    fn create_offline(&mut self) {
        let name = self.mcr.username.text.trim().to_owned();
        if let Some(err) = crate::accounts::offline_name_error(&name) {
            self.mcr.last_error = Some(err.to_owned());
            return;
        }
        let account = crate::accounts::Account::offline(&name);
        println!("[accounts] offline {name} ({})", account.uuid);
        self.accounts.insert(account);
        self.mcr.scroll = 0;
        self.mcr.username.clear();
        self.mcr.last_error = None;
        self.mcr.mode = Mode::List;
        self.save_accounts();
        if self.screens.last().copied() == Some(ScreenId::FirstAccount) {
            self.screens.pop();
            self.menu_focus = None;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// "Play" on an account row: make it the account a launch would use and
    /// refresh its Microsoft session.
    fn play_account(&mut self, index: usize) {
        let Some(account) = self.accounts.list.get(index).cloned() else {
            return;
        };
        if !self.accounts.select(index) {
            return;
        }
        self.mcr.last_error = None;
        self.save_accounts();
        // Refresh the session with the stored Microsoft refresh token, with the
        // panel open while it runs. Only an account stored without one needs
        // the full device-code sign-in.
        match crate::gui::config::play_session(&account) {
            Session::Renew => self.mcr.start_renew(account),
            Session::SignIn => self.mcr.start_login(),
            Session::Ready => {}
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Escape backs out of an account form first, then closes the screen. On
    /// the boot screen there is nothing to go back to, so it quits.
    fn escape(&mut self, event_loop: &ActiveEventLoop) {
        if self.assets.is_none() {
            event_loop.exit();
            return;
        }
        let Some(screen) = self.screens.last().copied() else {
            return;
        };
        if self.mcr.mode != Mode::List
            && matches!(screen, ScreenId::McRender | ScreenId::FirstAccount)
        {
            self.apply(MenuAction::McAuthBack, event_loop);
            return;
        }
        // The account chooser has no Escape: an account is required first.
        if screen == ScreenId::FirstAccount {
            return;
        }
        if screen == ScreenId::McRender {
            self.mcr.auth = None;
        }
        self.menu_focus = None;
        self.drag_slider = None;
        self.screens.pop();
    }

    /// Run a change against the pack list, rebuild the stack and persist it.
    /// Textures are re-resolved once per change, like vanilla's resource
    /// reload, and every held handle is swapped for the new one.
    fn change_packs(&mut self, change: impl FnOnce(&mut crate::assets::pack::Packs)) {
        let before = self.assets().packs.applied.clone();
        change(&mut self.assets_mut().packs);
        // A click that cannot change the stack (moving the top pack further
        // up, or the pinned default) must not re-decode every texture.
        if self.assets().packs.applied == before {
            return;
        }
        if let Err(err) = self.assets_mut().apply_packs() {
            eprintln!("[packs] {err}");
        }
        self.release_gpu_textures();
        self.settings.resource_packs = self.assets().packs.applied.clone();
        self.save_settings();
        let ui = self.ui();
        packscreen::clamp_scroll(self.assets.as_ref().expect(ASSETS_LOADED), ui, &mut self.pack_screen);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// A resource reload re-decodes every texture, so the GPU copies of the
    /// previous set are dead. They are re-uploaded lazily from the new
    /// `Arc<Texture>`s on the next frame; without this the backends' upload
    /// caches grew by ~300 MB over a handful of pack toggles.
    fn release_gpu_textures(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.purge_textures();
        }
        // Keep the decoded faces and the blur chain: the next frame's
        // `panorama_for` checks `Assets::generation` and only re-decodes when
        // the stack really changed the panorama art (a UI-only pack cannot).
        // The heap is trimmed a moment later, once the dropped uploads and
        // textures are actually gone.
        self.trim_at = Some(Instant::now() + Duration::from_millis(800));
    }

    /// `pack.openFolder`: reveal the packs folder in the platform file manager.
    fn open_pack_folder(&mut self) {
        let dir = self.assets().packs.dir.clone();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            eprintln!("[packs] {}: {err}", dir.display());
            return;
        }
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(err) = Command::new(opener).arg(&dir).spawn() {
            eprintln!("[packs] could not open {}: {err}", dir.display());
        }
    }

    /// `PackSelectionScreen.onFilesDrop`: a zip or folder dropped on the pack
    /// screen is copied into the packs folder and appears in the list.
    fn drop_pack(&mut self, path: PathBuf) {
        if self.screens.last().copied() != Some(ScreenId::ResourcePack) {
            println!(
                "[packs] open Resource Packs to install {}",
                path.display()
            );
            return;
        }
        match crate::assets::pack::install(&self.assets().packs.dir, &path) {
            Ok(id) => {
                println!("[packs] added {id}");
                if let Err(err) = self.assets_mut().rescan_packs() {
                    eprintln!("[packs] {err}");
                }
                self.release_gpu_textures();
                let ui = self.ui();
                packscreen::clamp_scroll(self.assets.as_ref().expect(ASSETS_LOADED), ui, &mut self.pack_screen);
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            Err(err) => eprintln!("[packs] {err}"),
        }
    }

    /// Copy the staged Video Settings into the live settings. A backend change
    /// rebuilds the renderer in place on every platform, so the window and
    /// everything it holds keep running. Returns false when the switch failed
    /// and the screen should stay open.
    fn commit_video(&mut self) -> bool {
        let mut pending = self.video.pending.clone();
        pending.gui_scale = pending.gui_scale.max(0);
        let target = pending.backend_kind();
        let previous = self.settings.clone();
        // Compare choices, not the live backend: "Auto" starts a concrete
        // backend, so comparing against `self.backend` made every Apply look
        // like a backend change and rebuilt (or relaunched) the renderer even
        // when only an unrelated video setting moved.
        let backend_changed = target != previous.backend_kind();
        let vsync_changed = pending.vsync != previous.vsync;
        self.settings = pending;
        self.next_frame = Instant::now();
        let faces = self.assets().panorama_set(&self.settings.panorama_set);
        self.title_mut().set_faces(faces);

        if backend_changed {
            // Apple swaps contexts on the live window too: the main thread is
            // busy creating the new one, but the window and its view stay
            // open, so the process, its log and its connections survive.
            if !self.switch_backend(target) {
                // Keep everything except the backend choice that failed.
                self.settings.backend = previous.backend;
                self.save_settings();
                // The failed switch recreates the previous backend; a window
                // that ends up with no renderer at all can only recover in a
                // fresh process.
                #[cfg(target_os = "macos")]
                {
                    if self.renderer.is_none() {
                        let _ = self.relaunch_into();
                    }
                }
                return false;
            }
        } else if vsync_changed {
            if let Some(renderer) = self.renderer.as_mut() {
                if let Err(err) = renderer.set_vsync(self.settings.vsync) {
                    eprintln!("[vsync] {err}");
                }
            }
        }
        self.save_settings();
        // Apply keeps the page open, so the staged copy has to follow what was
        // just committed; otherwise the next Apply compares the old choice with
        // the live one and switches all over again.
        self.video.pending = self.settings.clone();
        true
    }

    /// Last resort after an in-place switch on macOS failed and left the window
    /// without a renderer: save the settings and re-exec this binary so a
    /// working context is built from scratch. Returns false when the new
    /// process could not be started.
    #[cfg(target_os = "macos")]
    fn relaunch_into(&self) -> bool {
        // The caller already restored the settings that worked before the
        // failed switch; persist them for the new process.
        self.save_settings();
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                eprintln!("[backend] cannot locate this executable: {err}");
                return false;
            }
        };
        let mut command = Command::new(exe);
        // A pinned `--backend` would override the setting that was just saved,
        // which is the opposite of what Apply asked for.
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            if arg == "--backend" {
                args.next();
                continue;
            }
            if arg.starts_with("--backend=") {
                continue;
            }
            command.arg(arg);
        }
        println!("[backend] restarting to recover the renderer");
        match command.spawn() {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                eprintln!("[backend] restart failed: {err}");
                false
            }
        }
    }

    /// Replace the renderer without restarting: the old context is dropped
    /// first (two GL contexts cannot share one window), then the requested
    /// backend is created on the existing window. On failure the previous
    /// backend is recreated so the game keeps rendering. macOS uses this path
    /// as well; only a window left with no renderer falls back to
    /// [`Self::relaunch_into`].
    fn switch_backend(&mut self, kind: BackendKind) -> bool {
        if kind == self.backend && self.renderer.is_some() {
            return true;
        }
        let Some(window) = self.window.clone() else {
            return false;
        };
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let previous = self.backend;
        // Release the old context before the new one is created. Dropping it
        // implicitly (by overwriting the field) only happens at the assignment,
        // but the teardown is lazy and the old device can outlive it; two live
        // contexts on one window waste their drivers' memory, and on macOS a
        // Metal surface still attached to the view can hang the GL context
        // that takes over (and the reverse).
        if let Some(renderer) = self.renderer.take() {
            renderer.release();
        }
        self.frame = None;
        match Renderer::create_with_fallback(
            &window,
            width,
            height,
            kind,
            &self.settings.disabled_backends,
        ) {
            Ok((renderer, used)) => {
                println!("renderer: {} ({})", renderer.name(), used.as_key());
                self.renderer = Some(renderer);
                self.backend = used;
                // Store the choice the player made, not what it resolved to:
                // picking Auto must stay Auto across restarts and Applies.
                self.settings.backend = kind.as_key().to_owned();
                self.settings
                    .disabled_backends
                    .retain(|entry| entry != used.as_key());
                self.apply_vsync();
                self.next_frame = Instant::now();
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                true
            }
            Err(err) => {
                eprintln!("[backend] {} failed to start:\n{err}", kind.label());
                // Put the previous backend back so the window keeps drawing.
                match Renderer::create_with_fallback(
                    &window,
                    width,
                    height,
                    previous,
                    &self.settings.disabled_backends,
                ) {
                    Ok((renderer, used)) => {
                        println!("renderer: {} ({})", renderer.name(), used.as_key());
                        self.renderer = Some(renderer);
                        self.backend = used;
                        self.apply_vsync();
                        self.next_frame = Instant::now();
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                    }
                    Err(err) => eprintln!("no usable backend:\n{err}"),
                }
                false
            }
        }
    }

    fn apply_vsync(&mut self) {
        let enabled = self.settings.vsync;
        if let Some(renderer) = self.renderer.as_mut() {
            if let Err(err) = renderer.set_vsync(enabled) {
                eprintln!("[vsync] {err}");
            }
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let vertical = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(position) => position.y as f32 / 40.0,
        };
        if vertical == 0.0 {
            return;
        }
        let ui = self.ui();
        let mouse = self.mouse_gui(ui);
        match self.screens.last().copied() {
            Some(ScreenId::Language) => {
                menu::scroll_language(self.assets.as_ref().expect(ASSETS_LOADED), ui, &mut self.language, vertical)
            }
            Some(ScreenId::Sound) => {
                menu::scroll_sound(ui, &mut self.sound_screen, vertical)
            }
            Some(ScreenId::ResourcePack) => {
                packscreen::scroll_packs(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    &mut self.pack_screen,
                    mouse,
                    vertical,
                );
            }
            Some(ScreenId::McRender) => crate::gui::config::scroll_accounts(
                ui,
                &self.accounts,
                &mut self.mcr,
                vertical,
            ),
            Some(ScreenId::Singleplayer) => {
                worlds::scroll_select_world(ui, &mut self.singleplayer, vertical);
            }
            Some(ScreenId::Multiplayer) => {
                worlds::scroll_multiplayer(ui, &mut self.multiplayer, vertical);
            }
            Some(ScreenId::Customize) => {
                worlds::scroll_customize(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    self.customize_kind,
                    &mut self.customize,
                    vertical,
                );
            }
            Some(ScreenId::GameRules) => {
                worlds::scroll_game_rules(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    &mut self.game_rules,
                    vertical,
                );
            }
            Some(ScreenId::Experiments) => {
                worlds::scroll_experiments(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    &mut self.experiments,
                    vertical,
                );
            }
            Some(ScreenId::DataPacks) => {
                worlds::scroll_data_packs(
                    self.assets.as_ref().expect(ASSETS_LOADED),
                    ui,
                    &mut self.data_packs,
                    vertical,
                );
            }
            Some(ScreenId::Presets) => {
                worlds::scroll_presets(ui, &mut self.presets, vertical);
            }
            _ => {}
        }
    }
}

/// The window/taskbar icon: vanilla's `pack.png` from the asset set, so the
/// app is recognisable in a window list the way Minecraft is.
fn window_icon(root: &Path) -> Option<winit::window::Icon> {
    let image = image::open(root.join("assets/minecraft/pack.png"))
        .ok()?
        .to_rgba8();
    let (width, height) = image.dimensions();
    winit::window::Icon::from_rgba(image.into_raw(), width, height).ok()
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attributes = Window::default_attributes()
            .with_title(format!(
                "{} {}",
                crate::gui::title::NAME,
                crate::gui::title::VERSION
            ))
            .with_inner_size(PhysicalSize::new(self.options.width, self.options.height));
        if let Some(icon) = window_icon(&self.options.assets_root) {
            attributes = attributes.with_window_icon(Some(icon));
        }
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                eprintln!("failed to create window: {err}");
                event_loop.exit();
                return;
            }
        };

        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let requested = if self.options.backend_explicit {
            self.options.backend
        } else {
            self.settings.backend_kind()
        };
        let (renderer, used) = match Renderer::create_with_fallback(
            &window,
            width,
            height,
            requested,
            &self.settings.disabled_backends,
        ) {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!("[backend] {requested:?} failed to start:\n{err}");
                if self.options.backend_explicit {
                    match Renderer::create_with_fallback(
                        &window,
                        width,
                        height,
                        BackendKind::Auto,
                        &self.settings.disabled_backends,
                    ) {
                        Ok((renderer, fallback)) => {
                            // Remember what actually runs so Video Settings is
                            // truthful after a pinned backend failed.
                            self.settings.backend = fallback.as_key().to_owned();
                            (renderer, fallback)
                        }
                        Err(err) => {
                            eprintln!("no usable backend:\n{err}");
                            event_loop.exit();
                            return;
                        }
                    }
                } else {
                    // The backend picked in Video Settings is unusable. Disable
                    // it and go back to whatever worked before the switch.
                    if requested != BackendKind::Auto {
                        self.settings.disable_backend(requested);
                        eprintln!("[backend] disabled {}", requested.as_key());
                    }
                    self.settings.backend = BackendKind::Auto.as_key().to_owned();
                    self.save_settings();
                    let retry = self.settings.backend_kind();
                    match Renderer::create_with_fallback(
                        &window,
                        width,
                        height,
                        retry,
                        &self.settings.disabled_backends,
                    ) {
                        Ok(pair) => pair,
                        Err(err) => {
                            eprintln!("no usable backend:\n{err}");
                            event_loop.exit();
                            return;
                        }
                    }
                }
            }
        };
        println!("renderer: {} ({})", renderer.name(), used.as_key());

        self.renderer = Some(renderer);
        self.backend = used;
        self.apply_vsync();
        self.window = Some(window.clone());
        // The sound engine follows the window. A capture run is a frozen
        // frame, so it stays silent and deterministic like `--screenshot`.
        if self.options.capture.is_none() {
            let mut sound = Engine::new(self.options.sound, &self.settings.sound_device);
            println!("[sound] {}", sound.device());
            for category in Category::ALL {
                sound.set_volume(category, self.settings.sound_volumes[category.index()]);
            }
            self.sound = Some(sound);
        }
        self.last_frame = Instant::now();
        self.next_frame = Instant::now();
        self.last_resize = Instant::now();
        self.update_cursor();
        window.request_redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                self.last_resize = Instant::now();
                if let Some(renderer) = self.renderer.as_mut() {
                    let _ = renderer.resize(size.width, size.height);
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // A capture seeded through --cursor stays put; otherwise a
                // synthetic move (or the tiling WM focusing the window) would
                // replace it before the capture is taken.
                if !self.cursor_locked {
                    self.cursor = (position.x, position.y);
                }
                self.drag(event_loop);
            }
            WindowEvent::CursorLeft { .. } => {
                if !self.cursor_locked {
                    self.cursor = (-1.0, -1.0);
                    self.set_cursor_icon(CursorIcon::Default);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            WindowEvent::DroppedFile(path) => self.drop_pack(path),
            WindowEvent::MouseInput { state, button, .. } => {
                // A capture is a frozen frame, not an interactive session.
                if self.freeze {
                    return;
                }
                let was_down = self.mouse_down;
                self.mouse_down = state == ElementState::Pressed;
                if state == ElementState::Pressed && button == MouseButton::Left {
                    self.click(event_loop);
                } else if !self.mouse_down && was_down {
                    self.drag_slider = None;
                    self.language.scrolling = false;
                    worlds::release_scroll_drags(
                        &mut self.customize,
                        &mut self.presets,
                        &mut self.game_rules,
                        &mut self.experiments,
                        &mut self.data_packs,
                    );
                    match self.screens.last().copied() {
                        Some(ScreenId::Options)
                        | Some(ScreenId::Accessibility)
                        | Some(ScreenId::Sound) => {
                            // Immediate-apply sliders are written once the drag
                            // ends, not on every mouse-move event.
                            self.save_settings();
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.shift = modifiers.state().shift_key();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // A capture is a frozen frame: keys must not type into it or
                // press the highlighted button like a live session would.
                if self.freeze {
                    return;
                }
                if event.state == ElementState::Pressed {
                    if self.typing_create_world() && self.type_create_world(&event) {
                        self.update_cursor();
                        return;
                    }
                    if self.screens.last() == Some(&ScreenId::GameRules)
                        && self.game_rules.editing.is_some()
                        && self.type_game_rule(&event)
                    {
                        self.update_cursor();
                        return;
                    }
                    if self.typing_search() && self.type_search(&event) {
                        self.update_cursor();
                        return;
                    }
                    if self.typing_username() && self.type_username(&event) {
                        self.update_cursor();
                        return;
                    }
                    match event.logical_key {
                        Key::Named(NamedKey::F11) => {
                            if let Some(window) = &self.window {
                                let fullscreen = window.fullscreen().is_some();
                                window.set_fullscreen(if fullscreen {
                                    None
                                } else {
                                    Some(Fullscreen::Borderless(None))
                                });
                            }
                        }
                        // Escape closes a sub-screen, but on the title screen it
                        // does nothing: quitting goes through the Quit button.
                        Key::Named(NamedKey::Escape) => self.escape(event_loop),
                        // On the boot screen R retries a failed download.
                        Key::Character(ref text) if self.assets.is_none() => {
                            if text.eq_ignore_ascii_case("r") {
                                self.retry_boot();
                            }
                        }
                        // Tab / Shift+Tab move the last-used highlight. Arrow
                        // keys do not move focus; left/right adjust a focused
                        // slider below.
                        Key::Named(NamedKey::Tab) => {
                            let ui = self.ui();
                            if self.screens.is_empty() {
                                let forward = !self.shift;
                        self.title_mut().focus_next(forward);
                            } else {
                                self.cycle_menu_focus(ui, !self.shift);
                            }
                        }
                        Key::Named(NamedKey::ArrowLeft) => {
                            self.adjust_focused_slider(-1, event_loop);
                        }
                        Key::Named(NamedKey::ArrowRight) => {
                            self.adjust_focused_slider(1, event_loop);
                        }
                        // Enter and Space activate the highlighted widget, or
                        // the first widget on the screen when none is focused.
                        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                            self.activate(event_loop);
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.draw(event_loop);
                return;
            }
            _ => {}
        }
        // Cursor state follows hover changes, screen transitions, resizes and
        // keyboard focus changes. Redraw does not need a second widget build.
        self.update_cursor();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if let Some(at) = self.trim_at {
            if Instant::now() >= at {
                self.trim_at = None;
                // The frame that replaced the old textures still referenced
                // them; purge its uploads too and hand the heap back.
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.purge_textures();
                }
                trim_heap();
            }
        }
        // VSync outranks the frame cap: the swap already paces the loop to the
        // display, so a cap below the refresh rate would only add missed
        // deadlines, and one above it cannot be reached. Only a VSync-off run
        // is frame limited.
        if !self.settings.vsync && self.settings.max_fps < MAX_FPS_UNLIMITED {
            let budget = Duration::from_secs_f64(1.0 / self.settings.max_fps.max(1) as f64);
            let now = Instant::now();
            // A slot the last frame overran is skipped, never replayed.
            // `next_frame += budget` on an already-past deadline draws the
            // next frames back to back with no wait, and the loop then stalls
            // for as long as it burst. Only a wait longer than one budget
            // rewrites the deadline, so a slightly late wake keeps the phase.
            if now.saturating_duration_since(self.next_frame) > budget {
                self.next_frame = now;
            }
            if now < self.next_frame {
                // Sleep until the fixed-rate deadline, then draw directly.
                // The deadline is not reset on a late wake, so a scheduler
                // that oversleeps slightly does not lower the sustained rate.
                event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
                return;
            }
            self.next_frame += budget;
            event_loop.set_control_flow(ControlFlow::Poll);
            // The cap timer is the only clock here. Drawing from a redraw
            // callback as well would hand the pace to the compositor, and the
            // two clocks drift against each other: the swap waits for the
            // window server, one or more deadlines pass, and the loop then
            // has to choose between dropping frames and bursting through
            // them - the "steady 120, then a hitch to 60 for a moment"
            // pattern. So this branch draws for itself.
            self.draw(event_loop);
            return;
        }
        if self.settings.max_fps >= MAX_FPS_UNLIMITED && !self.settings.vsync {
            // No cap and no VSync: draw continuously from the event loop, one
            // present per frame. A surface that blocks on a drawable still
            // settles at the display's refresh rate; one whose present does not
            // wait (GL without vsync, Vulkan mailbox, Metal through the wgpu
            // backend's present thread) reports the loop's rate.
            event_loop.set_control_flow(ControlFlow::Poll);
            self.draw(event_loop);
            return;
        }
        // VSync on: the present is the clock. Draw from the event loop like the
        // uncapped path and let `present` block until the display has taken the
        // frame - OpenGL blocks in the swap, the wgpu backend waits for its
        // present thread - so exactly one frame is drawn per refresh. Asking
        // the compositor for a redraw on every iteration instead put a second
        // clock next to the swap: the two drift, deadlines are missed, and the
        // frames that were late then arrive together in a burst. The frame cap
        // stays untouched and ignored here.
        if self.backend == BackendKind::Software {
            // The software presenter has no display sync to wait on, so it
            // keeps the compositor-driven redraw instead of spinning a draw
            // loop that nothing throttles.
            event_loop.set_control_flow(ControlFlow::Wait);
            window.request_redraw();
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        self.draw(event_loop);
    }
}

/// Insert at a caret measured in `char`s, matching `EditBox`'s cursor units.
fn insert_at(text: &mut String, cursor: &mut usize, ch: char) {
    let byte = text
        .char_indices()
        .nth(*cursor)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    text.insert(byte, ch);
    *cursor += 1;
}

fn remove_before(text: &mut String, cursor: &mut usize) {
    if *cursor > 0 {
        *cursor -= 1;
        remove_at(text, *cursor);
    }
}

fn remove_at(text: &mut String, index: usize) {
    if let Some((byte, _)) = text.char_indices().nth(index) {
        text.remove(byte);
    }
}

fn print_bench(samples: &[f32]) {
    if samples.len() < 2 {
        println!("bench: not enough frames");
        return;
    }
    // The first samples include window/pipeline warmup.
    let warmup = samples.len().min(30);
    let mut ms: Vec<f32> = samples[warmup..]
        .iter()
        .map(|dt| dt * 1000.0)
        .filter(|ms| *ms > 0.0)
        .collect();
    if ms.is_empty() {
        println!("bench: not enough frames");
        return;
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f32| ms[((ms.len() - 1) as f32 * q).round() as usize];
    let mean: f32 = ms.iter().sum::<f32>() / ms.len() as f32;
    println!(
        "bench: {} frames ({} warmup dropped)  mean {:.2} ms ({:.1} fps)  min {:.2}  p50 {:.2}  p95 {:.2}  p99 {:.2}  max {:.2}",
        ms.len(),
        warmup,
        mean,
        1000.0 / mean,
        ms[0],
        at(0.50),
        at(0.95),
        at(0.99),
        ms[ms.len() - 1]
    );
}

/// Open a sign-in URL in the platform browser.
fn open_url(url: &str) {
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(err) = Command::new(opener).arg(url).spawn() {
        eprintln!("[accounts] could not open {url}: {err}");
    }
}

/// Return freed heap pages to the OS after a resource reload. Freed texture
/// buffers are megabytes each and glibc keeps them in its arenas otherwise,
/// which is what made a pack toggle look like it doubled resident memory.
fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        unsafe {
            malloc_trim(0);
        }
    }
}
