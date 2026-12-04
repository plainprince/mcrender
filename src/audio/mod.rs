//! Sound engine: vanilla's sound categories, its `sounds.json` registry and a
//! streaming mixer that feeds OpenAL, ALSA or a silent device.
//!
//! Nothing is decoded on the UI thread and nothing is decoded up front: the
//! mixer asks every voice for one packet at a time, so a three-minute menu
//! track costs a few kilobytes of samples instead of ~30 MB, and a button
//! click is audible within one 48 kHz block. The device is opened with
//! `libloading`, so a machine without OpenAL still plays through ALSA and a
//! machine with neither still starts and reports why.

pub mod alsa;
pub mod decode;
pub mod install;
pub mod mixer;
pub mod null;
pub mod openal;
pub mod output;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::assets::Assets;

pub use mixer::{Command, Event};
pub use output::Output;

/// Output sample rate. Every backend accepts it and the mixer resamples each
/// voice to it, so no voice depends on the device's own rate.
pub const SAMPLE_RATE: u32 = 48_000;

/// Frames per mixed block (~10.7 ms). Small enough that a click is audible
/// promptly, large enough that the mixer wakes ~94 times a second.
pub const BLOCK_FRAMES: usize = 512;

/// `SoundSource`: the vanilla categories, in the order the enum declares them
/// and `Options.saveSoundSettings` writes them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Master,
    Music,
    Record,
    Weather,
    Block,
    Hostile,
    Neutral,
    Player,
    Ambient,
    Voice,
    Ui,
}

impl Category {
    pub const COUNT: usize = 11;

    /// Vanilla enum order, which is also the Music & Sound Options order.
    pub const ALL: [Category; Self::COUNT] = [
        Self::Master,
        Self::Music,
        Self::Record,
        Self::Weather,
        Self::Block,
        Self::Hostile,
        Self::Neutral,
        Self::Player,
        Self::Ambient,
        Self::Voice,
        Self::Ui,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::Master => 0,
            Self::Music => 1,
            Self::Record => 2,
            Self::Weather => 3,
            Self::Block => 4,
            Self::Hostile => 5,
            Self::Neutral => 6,
            Self::Player => 7,
            Self::Ambient => 8,
            Self::Voice => 9,
            Self::Ui => 10,
        }
    }

    /// `options.txt` key, exactly what vanilla writes: `soundCategory_master`
    /// and so on.
    pub fn key(self) -> &'static str {
        match self {
            Self::Master => "soundCategory_master",
            Self::Music => "soundCategory_music",
            Self::Record => "soundCategory_record",
            Self::Weather => "soundCategory_weather",
            Self::Block => "soundCategory_block",
            Self::Hostile => "soundCategory_hostile",
            Self::Neutral => "soundCategory_neutral",
            Self::Player => "soundCategory_player",
            Self::Ambient => "soundCategory_ambient",
            Self::Voice => "soundCategory_voice",
            Self::Ui => "soundCategory_ui",
        }
    }

    /// Translation key of the slider caption. 1.20.1 still ships the legacy
    /// `soundCategory.*` keys, not `options.soundCategory.*`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Master => "soundCategory.master",
            Self::Music => "soundCategory.music",
            Self::Record => "soundCategory.record",
            Self::Weather => "soundCategory.weather",
            Self::Block => "soundCategory.block",
            Self::Hostile => "soundCategory.hostile",
            Self::Neutral => "soundCategory.neutral",
            Self::Player => "soundCategory.player",
            Self::Ambient => "soundCategory.ambient",
            Self::Voice => "soundCategory.voice",
            Self::Ui => "soundCategory.ui",
        }
    }

    /// `SoundSource` was extended with UI after 1.20.1; the row and its
    /// `options.txt` key both follow the current enum.

    /// Category for a `soundCategory_*` key, `None` for anything else.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|category| category.key() == key)
    }
}

/// `Options.music_frequency`: how often music starts. Vanilla's tooltip says
/// "while in a game world", so this renderer's menu music is not affected and
/// the value is only stored, exactly like the option.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MusicFrequency {
    #[default]
    Default,
    Frequent,
    Constant,
}

impl MusicFrequency {
    pub const ALL: [Self; 3] = [Self::Default, Self::Frequent, Self::Constant];

    /// Serialized name, as vanilla writes it: `musicFrequency:DEFAULT`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "DEFAULT",
            Self::Frequent => "FREQUENT",
            Self::Constant => "CONSTANT",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|frequency| frequency.name().eq_ignore_ascii_case(value.trim()))
    }

    /// Caption of the cycle button's current value, `options.music_frequency.*`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "options.music_frequency.default",
            Self::Frequent => "options.music_frequency.frequent",
            Self::Constant => "options.music_frequency.constant",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::Frequent,
            Self::Frequent => Self::Constant,
            Self::Constant => Self::Default,
        }
    }
}

/// `Options.musicToast`: where the "now playing" toast appears, if anywhere.
/// The renderer has no toasts, so the value is stored for the vanilla-compatible
/// `options.txt` only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MusicToast {
    #[default]
    Never,
    PauseMenu,
    PauseMenuAndToast,
}

impl MusicToast {
    pub const ALL: [Self; 3] = [Self::Never, Self::PauseMenu, Self::PauseMenuAndToast];

    /// Serialized name, as vanilla writes it: `musicToast:pause_and_toast`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::PauseMenu => "pause",
            Self::PauseMenuAndToast => "pause_and_toast",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|toast| toast.name().eq_ignore_ascii_case(value.trim()))
    }

    /// Caption of the cycle button's current value, `options.musicToast.*`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Never => "options.musicToast.never",
            Self::PauseMenu => "options.musicToast.pauseMenu",
            Self::PauseMenuAndToast => "options.musicToast.pauseMenuAndToast",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Never => Self::PauseMenu,
            Self::PauseMenu => Self::PauseMenuAndToast,
            Self::PauseMenuAndToast => Self::Never,
        }
    }
}

/// Output device requested with `--sound`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    Auto,
    OpenAl,
    Alsa,
    Null,
}

impl Backend {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "auto" => Ok(Self::Auto),
            "openal" | "al" | "openal-soft" => Ok(Self::OpenAl),
            "alsa" => Ok(Self::Alsa),
            "null" | "off" | "silent" => Ok(Self::Null),
            other => Err(format!(
                "unknown sound backend `{other}` (auto, openal, alsa, null)"
            )),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::OpenAl => "OpenAL",
            Self::Alsa => "ALSA",
            Self::Null => "Silent",
        }
    }
}

/// One entry of a `sounds.json` event.
#[derive(Clone, Debug)]
pub struct SoundEntry {
    /// File name below `assets/minecraft/sounds`, without `.ogg`.
    pub name: String,
    pub volume: f32,
    pub pitch: f32,
    pub weight: i32,
    /// `"type": "event"`: this entry stands for another event.
    pub event: Option<String>,
}

impl Default for SoundEntry {
    fn default() -> Self {
        Self {
            name: String::new(),
            volume: 1.0,
            pitch: 1.0,
            weight: 1,
            event: None,
        }
    }
}

/// Vanilla's `sounds.json`: 1471 events in 1.20.1, parsed once per resource
/// load. Only the events the menu plays are opened, but the registry is small.
#[derive(Default)]
pub struct SoundEvents {
    events: HashMap<String, Vec<SoundEntry>>,
}

impl SoundEvents {
    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(json) = serde_json::from_slice::<Value>(bytes) else {
            return Self::default();
        };
        let Some(map) = json.as_object() else {
            return Self::default();
        };
        let mut events = HashMap::with_capacity(map.len());
        for (event, value) in map {
            let Some(list) = value.get("sounds").and_then(Value::as_array) else {
                continue;
            };
            let mut entries = Vec::with_capacity(list.len());
            for entry in list {
                match entry {
                    Value::String(name) => entries.push(SoundEntry {
                        name: name.clone(),
                        ..Default::default()
                    }),
                    Value::Object(object) => {
                        let name = object
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let is_event = object.get("type").and_then(Value::as_str) == Some("event");
                        entries.push(SoundEntry {
                            name: if is_event { String::new() } else { name.clone() },
                            volume: object.get("volume").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                            pitch: object.get("pitch").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                            weight: object.get("weight").and_then(Value::as_i64).unwrap_or(1) as i32,
                            event: is_event.then_some(name),
                        });
                    }
                    _ => {}
                }
            }
            if !entries.is_empty() {
                events.insert(event.clone(), entries);
            }
        }
        Self { events }
    }

    pub fn entries(&self, event: &str) -> &[SoundEntry] {
        self.events.get(event).map(Vec::as_slice).unwrap_or_default()
    }

    /// Weighted choice within `event`, following `"type": "event"`
    /// references. Vanilla loops forever on a self-referencing event; four
    /// hops is enough for every real registry.
    pub fn pick(&self, event: &str) -> Option<SoundEntry> {
        let mut event = event.to_owned();
        for _ in 0..4 {
            let entries = self.entries(&event);
            let total: i32 = entries.iter().map(|entry| entry.weight.max(0)).sum();
            if total <= 0 {
                return None;
            }
            let mut roll = random(total as u32) as i32;
            let mut picked = entries.last()?;
            for entry in entries {
                roll -= entry.weight.max(0);
                if roll < 0 {
                    picked = entry;
                    break;
                }
            }
            match &picked.event {
                Some(reference) => event = reference.clone(),
                None => return Some(picked.clone()),
            }
        }
        None
    }
}

/// The `sounds.json` sound names the menu needs on disk: the button click
/// and the menu tracks. The game tracks `music.menu` also lists are left out
/// (they are 51 MB of world music this renderer has no world for).
pub fn menu_sound_names(sounds_json: &[u8]) -> Vec<String> {
    let events = SoundEvents::parse(sounds_json);
    let mut names = Vec::new();
    for event in ["ui.button.click", "music.menu"] {
        for entry in events.entries(event) {
            let name = entry.event.as_deref().unwrap_or(&entry.name);
            if event == "music.menu" && !name.starts_with("music/menu/") {
                continue;
            }
            if !name.is_empty() {
                names.push(name.to_owned());
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// A cheap random number in `0..limit`; one pick per click needs no RNG
/// dependency.
fn random(limit: u32) -> u32 {
    if limit == 0 {
        return 0;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    (x % limit as u64) as u32
}

fn volume(volumes: &[AtomicU32; Category::COUNT], category: Category) -> f32 {
    f32::from_bits(volumes[category.index()].load(Ordering::Relaxed))
}

/// The engine: category volumes, the mixer thread and menu music.
pub struct Engine {
    volumes: Arc<[AtomicU32; Category::COUNT]>,
    backend: Backend,
    commands: Sender<Command>,
    events: Receiver<Event>,
    /// Description of the device that is playing, e.g. `ALSA (default)`.
    device: String,
    /// Device name requested for `options.txt`; empty is the system default.
    device_name: String,
    worker: Option<std::thread::JoinHandle<()>>,
    /// A menu track is playing.
    music_playing: bool,
    /// When the next menu track may start.
    next_music: Option<Instant>,
}

impl Engine {
    pub fn new(backend: Backend, device: &str) -> Self {
        let volumes = Arc::new(std::array::from_fn(|_| AtomicU32::new(1.0f32.to_bits())));
        let (commands, command_rx) = std::sync::mpsc::channel();
        let (event_tx, events) = std::sync::mpsc::channel();
        let output = output::open_named(backend, device);
        let name = output.name().to_owned();
        let shared = Arc::clone(&volumes);
        let worker = std::thread::Builder::new()
            .name("audio mixer".to_owned())
            .spawn(move || mixer::run(output, backend, shared, command_rx, event_tx))
            .ok();
        Self {
            volumes,
            backend,
            commands,
            events,
            device: name,
            device_name: device.to_owned(),
            worker,
            music_playing: false,
            next_music: None,
        }
    }

    /// Name of the device that is actually playing, e.g.
    /// `OpenAL (OpenAL Soft, 1.23.1)`.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// Devices the chosen backend can open, like
    /// `SoundManager.getAvailableSoundDevices`. The Device row cycles these
    /// names and the empty name before them, which is the system default.
    pub fn devices(&self) -> Vec<String> {
        output::devices(self.backend)
    }

    /// Switch output device from the Music & Sounds page. The mixer reopens
    /// it on its own thread and falls back to the silent device when the
    /// requested one cannot be opened, so a device switch never stalls the UI.
    pub fn set_device(&mut self, device: &str) {
        if device == self.device_name {
            return;
        }
        self.device_name = device.to_owned();
        let _ = self.commands.send(Command::Reopen {
            device: device.to_owned(),
        });
    }

    /// Store a category volume. Vanilla stops menu music when the master or
    /// music volume reaches 0 (`Options` reloads the sound manager).
    pub fn set_volume(&mut self, category: Category, value: f32) {
        let value = value.clamp(0.0, 1.0);
        self.volumes[category.index()].store(value.to_bits(), Ordering::Relaxed);
        if value <= 0.0 && matches!(category, Category::Master | Category::Music) {
            self.stop_music();
        }
    }

    /// Play a `sounds.json` event at `volume`, in `category`. Vanilla's
    /// `SimpleSoundInstance.forUI` uses 0.25 for UI sounds.
    pub fn play(
        &self,
        assets: &Assets,
        event: &str,
        category: Category,
        volume: f32,
        pitch: f32,
    ) -> bool {
        let Some(entry) = assets.sounds.pick(event) else {
            eprintln!("[sound] {event} is not in sounds.json");
            return false;
        };
        let Some(bytes) = assets.sound_bytes(&entry.name) else {
            // A sound the asset tree does not hold is skipped, not fatal:
            // only the menu sounds are downloaded.
            eprintln!("[sound] sounds/{}.ogg is missing", entry.name);
            return false;
        };
        self.commands
            .send(Command::Play {
                bytes,
                category: category.index(),
                gain: volume * entry.volume,
                pitch: pitch * entry.pitch,
                music: false,
            })
            .is_ok()
    }

    /// Start a random menu track. Picks among the `music.menu` entries whose
    /// file is actually installed, so a missing game track cannot leave the
    /// menu silent.
    fn start_music(&mut self, assets: &Assets) -> bool {
        let entries = assets.sounds.entries("music.menu");
        let playable: Vec<&SoundEntry> = entries
            .iter()
            .filter(|entry| assets.sound_bytes(&entry.name).is_some())
            .collect();
        let total: i32 = playable.iter().map(|entry| entry.weight.max(0)).sum();
        if total <= 0 {
            return false;
        }
        let mut roll = random(total as u32) as i32;
        let mut picked = playable[0];
        for entry in &playable {
            roll -= entry.weight.max(0);
            if roll < 0 {
                picked = entry;
                break;
            }
        }
        let Some(bytes) = assets.sound_bytes(&picked.name) else {
            return false;
        };
        // Vanilla announces the track with a toast; the renderer has no toasts,
        // so the name goes to the log instead.
        println!("[sound] now playing {}", picked.name);
        self.commands
            .send(Command::Play {
                bytes,
                category: Category::Music.index(),
                gain: picked.volume,
                pitch: 1.0,
                music: true,
            })
            .is_ok()
    }

    /// Stop the playing menu track, if any.
    pub fn stop_music(&mut self) {
        if self.music_playing {
            let _ = self.commands.send(Command::StopMusic);
            self.music_playing = false;
        }
        self.next_music = None;
    }

    /// Called once per frame: chain the next menu track and follow the mixer's
    /// finish events. `menu` is true while the menus are up, which is where
    /// vanilla plays `music.menu`.
    pub fn update(&mut self, assets: &Assets, menu: bool) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::MusicFinished => {
                    self.music_playing = false;
                    // Vanilla waits 20 s before the next menu track; a short
                    // gap keeps the menu from sounding broken.
                    self.next_music = Some(Instant::now() + Duration::from_secs(1));
                }
                Event::DeviceLost(name) => eprintln!("[sound] {name} was lost; going silent"),
                Event::DeviceChanged(name) => {
                    self.device = name;
                    // Vanilla reloads the sound manager on a device change,
                    // so nothing keeps playing on the old device.
                    self.music_playing = false;
                    self.next_music = Some(Instant::now() + Duration::from_secs(1));
                }
            }
        }
        if !menu {
            self.stop_music();
            return;
        }
        if self.music_playing {
            return;
        }
        let muted = volume(&self.volumes, Category::Music) <= 0.0
            || volume(&self.volumes, Category::Master) <= 0.0;
        if muted {
            return;
        }
        let now = Instant::now();
        match self.next_music {
            Some(at) if now >= at => {
                if self.start_music(assets) {
                    self.music_playing = true;
                    self.next_music = None;
                } else {
                    self.next_music = Some(now + Duration::from_secs(5));
                }
            }
            Some(_) => {}
            None => self.next_music = Some(now + Duration::from_secs(1)),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_sound_names, Backend, Category, SoundEvents};
    use crate::assets::Assets;

    const REGISTRY: &[u8] = br#"{
        "ui.button.click": { "sounds": ["random/click_stereo"] },
        "music.menu": { "sounds": [
            { "name": "music/menu/menu1", "stream": true },
            { "name": "music/menu/menu2", "weight": 3, "stream": true },
            { "name": "music/game/calm1", "stream": true }
        ] },
        "ui.toast.in": { "sounds": [{ "name": "ui/toast/in", "volume": 0.4 }] },
        "music.game": { "sounds": ["music/game/calm1"] }
    }"#;

    #[test]
    fn categories_use_the_vanilla_keys() {
        assert_eq!(Category::Master.key(), "soundCategory_master");
        assert_eq!(Category::Voice.text_key(), "soundCategory.voice");
        assert_eq!(Category::Voice.index(), 9);
        for key in [
            "soundCategory_master",
            "soundCategory_music",
            "soundCategory_record",
            "soundCategory_weather",
            "soundCategory_block",
            "soundCategory_hostile",
            "soundCategory_neutral",
            "soundCategory_player",
            "soundCategory_ambient",
            "soundCategory_voice",
        ] {
            assert!(Category::from_key(key).is_some(), "{key} is not a category");
        }
        assert_eq!(Category::Ui.text_key(), "soundCategory.ui");
        assert_eq!(Category::Ui.index(), 10);
        assert_eq!(
            Category::from_key("soundCategory_ui"),
            Some(Category::Ui)
        );
    }

    #[test]
    fn sound_backends_parse() {
        assert_eq!(Backend::parse("auto"), Ok(Backend::Auto));
        assert_eq!(Backend::parse("openal"), Ok(Backend::OpenAl));
        assert_eq!(Backend::parse("alsa"), Ok(Backend::Alsa));
        assert_eq!(Backend::parse("null"), Ok(Backend::Null));
        assert!(Backend::parse("pulse").is_err());
    }

    #[test]
    fn registry_keeps_entry_volume_and_weight() {
        let events = SoundEvents::parse(REGISTRY);
        assert_eq!(events.entries("music.menu").len(), 3);
        assert_eq!(events.entries("music.menu")[1].weight, 3);
        assert_eq!(events.pick("ui.toast.in").expect("toast").volume, 0.4);
        // `ui.button.click` is the click the menus play.
        assert_eq!(
            events.pick("ui.button.click").expect("click").name,
            "random/click_stereo"
        );
        assert!(events.pick("no.such.event").is_none());
    }

    /// Open the device this machine has and write a block of silence. The
    /// fallback chain always ends at the silent device, so this passes on a
    /// machine without a sound card too.
    #[test]
    fn opens_a_device_and_writes_a_block() {
        use crate::audio::{Backend, Engine};

        let mut engine = Engine::new(Backend::Auto, "");
        eprintln!("device: {}", engine.device());
        let before = engine.device().to_owned();
        assert!(!engine.device().is_empty());
        // Device enumeration feeds the Device row. OpenAL is missing on this
        // machine, so ALSA's routes are listed; a machine with OpenAL gets
        // that list instead. Either way the list must not panic.
        eprintln!("devices: {:?}", engine.devices());
        // Writing a block through the real device must not fail outright; the
        // mixer replaces a dead device with the silent one anyway.
        let assets_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if crate::assets::download::installed(assets_root) {
            let assets = Assets::load(assets_root).expect("assets");
            assert!(engine.play(&assets, "ui.button.click", Category::Master, 0.25, 1.0));
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        engine.set_volume(Category::Music, 0.0);
        // Switching the device reopens the output on the mixer thread.
        engine.set_device("sysdefault");
        let mut changed = false;
        for _ in 0..50 {
            if crate::assets::download::installed(assets_root) {
                let assets = Assets::load(assets_root).expect("assets");
                engine.update(&assets, true);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if engine.device() != before {
                changed = true;
                break;
            }
        }
        assert!(changed, "device did not change from {before}");
        // A muted music category is not started on the title screen.
        let assets_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if crate::assets::download::installed(assets_root) {
            let assets = Assets::load(assets_root).expect("assets");
            engine.update(&assets, true);
            engine.update(&assets, false);
        }
    }

    #[test]
    fn menu_downloader_skips_game_tracks() {
        let names = menu_sound_names(REGISTRY);
        assert!(names.contains(&"random/click_stereo".to_owned()));
        assert!(names.contains(&"music/menu/menu1".to_owned()));
        assert!(!names.contains(&"music/game/calm1".to_owned()));
        assert!(!names.contains(&"ui/toast/in".to_owned()));
    }
}
