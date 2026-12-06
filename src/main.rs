mod accounts;
mod app;
mod audio;
mod settings;
mod assets;
mod canvas;
mod gfx;
mod gui;

use std::path::PathBuf;

use assets::Assets;
use gfx::software::Software;
use gfx::{BackendKind, Frame};
use gui::title::TitleScreen;
use gui::Ui;


pub struct Options {
    pub screenshot: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// 0 = auto (vanilla default), otherwise a fixed GUI scale.
    pub gui_scale: i32,
    pub time: f64,
    pub splash: Option<usize>,
    pub cursor: (i32, i32),
    pub assets_root: PathBuf,
    pub backend: BackendKind,
    /// True when `--backend` was passed, so the run ignores `options.txt`.
    pub backend_explicit: bool,
    /// Capture one window frame after a few frames, then exit (OpenGL).
    pub capture: Option<PathBuf>,
    /// Draw the FPS / frame-time overlay above everything.
    pub debug: bool,
    /// Open a settings screen on startup (for screenshots and testing).
    pub screen: Option<gui::menu::ScreenId>,
    /// Create New World tab to select when `--screen createworld*` is used.
    pub screen_tab: Option<usize>,
    /// World type to preselect for the customize and presets captures.
    pub screen_world_type: Option<usize>,
    /// Run the normal window loop for this many seconds, print frame-time
    /// statistics and exit.
    pub bench: f64,
    /// Output device for the sound engine (`--sound`).
    pub sound: audio::Backend,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            screenshot: None,
            width: 854,
            height: 480,
            gui_scale: 0,
            time: 0.0,
            splash: None,
            cursor: (-1, -1),
            assets_root: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            backend: BackendKind::Auto,
            backend_explicit: false,
            capture: None,
            debug: false,
            screen: None,
            screen_tab: None,
            screen_world_type: None,
            bench: 0.0,
            sound: audio::Backend::Auto,
        }
    }
}

impl Options {
    fn parse() -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let (key, inline) = match arg.split_once('=') {
                Some((key, value)) => (key.to_owned(), Some(value.to_owned())),
                None => (arg.clone(), None),
            };
            let mut value = |name: &str| -> Result<String, String> {
                if let Some(value) = inline.clone() {
                    Ok(value)
                } else {
                    args.next()
                        .ok_or_else(|| format!("missing value for {name}"))
                }
            };
            match key.as_str() {
                "--screenshot" | "-s" => {
                    options.screenshot = Some(PathBuf::from(value("--screenshot")?))
                }
                "--width" => {
                    options.width = value("--width")?
                        .parse()
                        .map_err(|_| "invalid --width".to_string())?
                }
                "--height" => {
                    options.height = value("--height")?
                        .parse()
                        .map_err(|_| "invalid --height".to_string())?
                }
                "--scale" | "--gui-scale" => {
                    options.gui_scale = value("--scale")?
                        .parse()
                        .map_err(|_| "invalid --scale".to_string())?
                }
                "--time" => {
                    options.time = value("--time")?
                        .parse()
                        .map_err(|_| "invalid --time".to_string())?
                }
                "--splash" => {
                    options.splash = Some(
                        value("--splash")?
                            .parse()
                            .map_err(|_| "invalid --splash".to_string())?,
                    )
                }
                "--cursor" => {
                    let raw = value("--cursor")?;
                    let (x, y) = raw
                        .split_once(',')
                        .ok_or_else(|| "expected --cursor X,Y".to_string())?;
                    options.cursor = (
                        x.trim()
                            .parse()
                            .map_err(|_| "invalid --cursor".to_string())?,
                        y.trim()
                            .parse()
                            .map_err(|_| "invalid --cursor".to_string())?,
                    );
                }
                "--backend" => {
                    options.backend = BackendKind::parse(&value("--backend")?)?;
                    options.backend_explicit = true;
                }
                "--list-backends" => {
                    list_backends();
                    std::process::exit(0);
                }
                "--sound" => options.sound = audio::Backend::parse(&value("--sound")?)?,
                "--assets" => options.assets_root = PathBuf::from(value("--assets")?),
                "--capture" => options.capture = Some(PathBuf::from(value("--capture")?)),
                "--debug" => options.debug = true,
                "--bench" => {
                    options.bench = value("--bench")?
                        .parse()
                        .map_err(|_| "invalid --bench".to_string())?
                }
                "--screen" => {
                    options.screen = Some(match value("--screen")?.as_str() {
                        "options" => gui::menu::ScreenId::Options,
                        "mcrender" | "config" => gui::menu::ScreenId::McRender,
                        "sound" | "sounds" => gui::menu::ScreenId::Sound,
                        "video" => gui::menu::ScreenId::Video,
                        "language" => gui::menu::ScreenId::Language,
                        "accessibility" => gui::menu::ScreenId::Accessibility,
                        "resourcepack" | "resourcepacks" | "packs" => {
                            gui::menu::ScreenId::ResourcePack
                        }
                        "singleplayer" | "selectworld" => {
                            gui::menu::ScreenId::Singleplayer
                        }
                        "multiplayer" | "servers" => gui::menu::ScreenId::Multiplayer,
                        "warning" | "safety" => gui::menu::ScreenId::MultiplayerWarning,
                        "realms" | "missing" => gui::menu::ScreenId::Missing,
                        "createworld" | "worldcreate" => {
                            options.screen_tab = Some(0);
                            gui::menu::ScreenId::CreateWorld
                        }
                        "createworldworld" | "worldcreateworld" => {
                            options.screen_tab = Some(1);
                            gui::menu::ScreenId::CreateWorld
                        }
                        "createworldmore" | "worldcreatemore" => {
                            options.screen_tab = Some(2);
                            gui::menu::ScreenId::CreateWorld
                        }
                        "customizeflat" => {
                            options.screen_world_type = Some(1);
                            gui::menu::ScreenId::Customize
                        }
                        "customizesinglebiome" | "customizebiome" => {
                            options.screen_world_type = Some(4);
                            gui::menu::ScreenId::Customize
                        }
                        "presets" | "flatpresets" => gui::menu::ScreenId::Presets,
                        "gamerules" => gui::menu::ScreenId::GameRules,
                        "experiments" => gui::menu::ScreenId::Experiments,
                        "datapacks" | "datapack" => gui::menu::ScreenId::DataPacks,
                        other => return Err(format!("unknown screen `{other}`")),
                    })
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(options)
    }
}

fn print_help() {
    println!(
        "mcrender - Minecraft: Java Edition menu renderer\n\n\
         USAGE:\n    mcrender [OPTIONS]\n\n\
         OPTIONS:\n\
         \x20   --screenshot PATH   render one frame headlessly to a PNG and exit\n\
         \x20   --width N           framebuffer width (default 854)\n\
         \x20   --height N          framebuffer height (default 480)\n\
         \x20   --scale N           GUI scale; 0 = auto (default)\n\
         \x20   --time SECONDS      title-screen animation time (default 0)\n\
         \x20   --splash INDEX      pick a specific splash line\n\
         \x20   --cursor X,Y        pointer position in physical pixels\n\
         \x20   --backend NAME      auto | software | vulkan | d3d12 | metal | gl | gl4 | gl3 | gl2 | gl1\n\
         \x20   --list-backends     probe this machine and print usable backends\n\
         \x20   --sound NAME        auto | openal | alsa | null (UI sounds and menu music)\n\
         \x20   --capture PATH      grab one window frame (OpenGL backends) then exit\n\
         \x20   --debug             overlay FPS, frame time and a frame-time chart\n\
         \x20   --screen NAME       open a menu: options | sound | video | language | accessibility | resourcepack | mcrender | singleplayer | multiplayer | warning | createworld | createworldworld | createworldmore | customizeflat | customizesinglebiome | presets | gamerules | experiments | datapacks\n\
         \x20   --bench SECONDS     measure frame times for a while, print stats, exit\n\
         \x20   --assets DIR        project root containing assets/ (default: crate root)\n\
         \x20   --help              show this help\n\n\
         Auto picks Direct3D 12 on Windows, Vulkan on Linux, Metal on macOS and\n\
         falls back through OpenGL 4.x/3.3/2.1, then to the software rasteriser.\n\
         Fixed-function OpenGL 1.x is opt-in only (--backend gl1) and is not\n\
         available on macOS.\n\n\
         The vanilla assets are downloaded from Mojang on first launch; the game\n\
         then asks for an offline username or a Microsoft account. Both stay\n\
         editable on the MCRender page in Options."
    );
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = Options::parse()?;
    let settings_path = options.assets_root.join("options.txt");
    let mut settings = crate::settings::Settings::load(&settings_path);
    let accounts = accounts::Accounts::load(&options.assets_root);
    // No OpenAL on the machine: install OpenAL Soft once, before a device
    // is opened, so the mixer plays through it instead of falling back to
    // ALSA. Captures stay offline and silent, and `--sound alsa|null` asks
    // for something else.
    if options.screenshot.is_none()
        && options.capture.is_none()
        && matches!(
            options.sound,
            audio::Backend::Auto | audio::Backend::OpenAl
        )
    {
        // With PipeWire's library installed but no server running, OpenAL's
        // PipeWire driver fails to load `client.conf` on every device open and
        // floods the log before falling back to ALSA. Point it at PulseAudio
        // and ALSA for this process when no server is there.
        audio::install::use_alsa_without_pipewire(&options.assets_root);
        if let Some(library) = audio::install::ensure(&options.assets_root) {
            audio::openal::set_local_library(library);
        }
    }
    // A headless capture has no window to show the boot screen on, so a fresh
    // asset root is filled before the frame is rendered.
    if options.screenshot.is_some() && !assets::download::installed(&options.assets_root) {
        println!("assets missing; downloading from Mojang");
        assets::download::install_blocking(&options.assets_root, false)?;
    }
    if !assets::download::installed(&options.assets_root) {
        // First launch: show the download screen, then continue into the title
        // screen in the same window.
        return app::run_boot(options, settings, settings_path, accounts);
    }
    let (assets, mut title) = load_game(
        &options.assets_root,
        &mut settings,
        options.splash,
        options.time,
    )?;

    if let Some(path) = options.screenshot.clone() {
        let width = options.width;
        let height = options.height;
        let ui = Ui::new(width, height, settings.gui_scale);
        let splash_line = title.splash().to_owned();
        let layout = gui::title::Layout::new(ui, &assets);
        let buttons = format!(
            "buttons: singleplayer {:?}, multiplayer {:?}, realms {:?}, options {:?}, quit {:?}",
            layout.singleplayer, layout.multiplayer, layout.realms, layout.options, layout.quit
        );
        let backend = if options.backend_explicit {
            options.backend
        } else {
            settings.backend_kind()
        };
        // Menus come from the interactive renderer, so `--screen` captures the
        // menu it names instead of silently drawing the title screen.
        let frame = if options.screen.is_some() {
            app::render_still(assets, title, options, settings, settings_path, accounts)?
        } else {
            let mut frame = Frame::new(width, height, ui.scale);
            title.render(
                &mut frame,
                &assets,
                ui,
                options.cursor,
                gui::panorama::DEFAULT_FOV_DEGREES,
                !settings.hide_splash,
                settings.monochrome_logo,
            );
            frame
        };
        let pixels = render_pixels(&frame, backend)?;
        canvas::save_pixels_png(&path, frame.width, frame.height, &pixels)?;

        println!(
            "wrote {} ({}x{}, GUI scale {} -> {}x{} GUI px)",
            path.display(),
            width,
            height,
            ui.scale,
            ui.width,
            ui.height
        );
        println!("splash: {splash_line}");
        println!("{buttons}");
        return Ok(());
    }

    app::run(assets, title, options, settings, settings_path, accounts)
}

/// Read the asset tree, restore the saved language and pack stack, and create
/// the title screen. Shared by the normal start and by the boot downloader
/// once it has filled a fresh `assets/`.
pub(crate) fn load_game(
    root: &std::path::Path,
    settings: &mut crate::settings::Settings,
    splash: Option<usize>,
    time: f64,
) -> Result<(Assets, TitleScreen), String> {
    let mut assets = Assets::load(root)?;
    if !assets.set_language(&settings.language) {
        let _ = assets.set_language("en_us");
        settings.language = "en_us".to_owned();
    }
    // First launch: `options.txt` does not exist yet, so every pack already
    // installed in `resourcepacks/` applies itself, lowest priority first.
    // The stack is saved right away, so this happens once per fresh install:
    // later starts follow `options.txt`, including a pack turned off in the
    // menu. The built-in packs stay offered, never applied on their own.
    if !root.join("options.txt").is_file() {
        let installed = assets.packs.installed_ids();
        if !installed.is_empty() {
            settings.resource_packs = installed;
            if let Err(err) = settings.save(&root.join("options.txt")) {
                eprintln!("[settings] {err}");
            }
        }
    }
    // Apply the resource packs recorded in `options.txt` before the first
    // texture resolves, so the title screen already shows the pack's art.
    let applied = settings.resource_packs.clone();
    if let Err(err) = assets.set_applied_packs(applied) {
        eprintln!("[packs] {err}");
        let _ = assets.set_applied_packs(Vec::new());
    }
    settings.resource_packs = assets.packs.applied.clone();
    if !assets
        .panorama_sets
        .iter()
        .any(|set| set.name == settings.panorama_set)
    {
        settings.panorama_set = assets.panorama_sets[0].name.clone();
    }
    let mut title = TitleScreen::new(assets.panorama_set(&settings.panorama_set));
    title.set_splash(&assets.splashes, splash);
    title.set_speed(settings.panorama_speed * gui::panorama::YAW_SPEED);
    title.set_time(time);
    Ok((assets, title))
}

/// Render a frame with a specific backend and return `0xAARRGGBB` pixels.
fn render_pixels(frame: &Frame, backend: BackendKind) -> Result<Vec<u32>, String> {
    use gfx::wgpu_backend::render_offscreen;
    match backend {
        BackendKind::Auto | BackendKind::Software => {
            let mut software = Software::new(frame.width, frame.height);
            software.render(frame);
            Ok(software.pixels().to_vec())
        }
        BackendKind::Vulkan => render_offscreen(frame, wgpu::Backends::VULKAN),
        BackendKind::Dx12 => render_offscreen(frame, wgpu::Backends::DX12),
        BackendKind::Metal => render_offscreen(frame, wgpu::Backends::METAL),
        other => Err(format!(
            "{other:?} cannot render screenshots yet; use auto, software, vulkan, d3d12 or metal"
        )),
    }
}

fn list_backends() {
    println!("mcrender backend probe");
    println!("  software: always available (CPU reference rasteriser)");
    if crate::gfx::gl1_available() {
        println!(
            "  opengl: gl4 (4.6-4.1 core), gl3 (3.3/3.0), gl2 (2.1), gl1 (fixed function); probed when a window opens"
        );
    } else {
        println!(
            "  opengl: gl4 (4.6-4.1 core), gl3 (3.3/3.0), gl2 (2.1); gl1 is unsupported on macOS; probed when a window opens"
        );
    }
    for (name, backends) in [
        ("vulkan", wgpu::Backends::VULKAN),
        ("d3d12", wgpu::Backends::DX12),
        ("metal", wgpu::Backends::METAL),
        ("wgpu-gl", wgpu::Backends::GL),
    ] {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let adapters = instance.enumerate_adapters(backends);
        if adapters.is_empty() {
            println!("  {name}: unavailable");
        }
        for adapter in adapters {
            let info = adapter.get_info();
            println!(
                "  {name}: {} ({:?}, {:?})",
                info.name, info.device_type, info.backend
            );
        }
    }
}
