//! Game settings, stored in a vanilla-compatible `options.txt`.
//!
//! Renderer-specific keys are extra lines that vanilla Minecraft ignores:
//! `graphicsBackend` (the last backend chosen in Video Settings) and
//! `disabledBackends` (backends that failed to start and must not be retried).

use std::path::Path;

use crate::audio::{Category, MusicFrequency, MusicToast};
use crate::gfx::BackendKind;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub language: String,
    /// 0 = auto, otherwise 1..=max_scale.
    pub gui_scale: i32,
    /// 10..=260 in steps of 10; 260 is vanilla's "Unlimited".
    pub max_fps: i32,
    pub vsync: bool,
    /// Panorama field of view in degrees. This renderer has no world, so the
    /// Options FOV slider; also the menu panorama projection.
    pub fov: i32,
    /// Selected title panorama set, named after the client version it came
    /// from (e.g. `1.20.1`, `1.21.1`, `26.3`).
    pub panorama_set: String,
    /// Panorama Scroll Speed, `0.0..=1.0`: vanilla's multiplier, 1.0 = 100 %
    /// and the default. It becomes degrees per second in the title screen.
    pub panorama_speed: f32,
    /// Vanilla's `menuBackgroundBlurriness`, 0..=10: 0 is "OFF", 1..10 are
    /// the option's whole steps. The renderer multiplies it by ten wherever a
    /// blur strength is needed.
    pub menu_blur: i32,
    /// Chat delay in seconds, 0.0..=6.0 in 0.1 s steps (0 is "None").
    pub chat_delay: f32,
    /// Notification display time multiplier, 0.5..=10.0 in 0.1x steps.
    pub notification_time: f32,
    /// Per-category sound volumes, 0.0..=1.0, indexed by
    /// [`Category::index`]. Vanilla writes them as
    /// `soundCategory_master:1.0` and so on, and a category is always
    /// multiplied by Master.
    pub sound_volumes: [f32; Category::COUNT],
    /// Closed captions, `options.showSubtitles`: subtitles for played
    /// sounds. The Music & Sounds page toggles it; drawing the subtitles
    /// comes later.
    pub subtitles: bool,
    /// `options.hideSplashTexts`: no splash on the title screen.
    pub hide_splash: bool,
    /// `options.darkMojangStudiosBackgroundColor`, which vanilla labels
    /// "Monochrome Logo": the title logo is drawn in greys.
    pub monochrome_logo: bool,
    /// `options.skipMultiplayerWarning`: the "Caution: Third-Party Online
    /// Play" dialog is not shown before the server list again.
    pub skip_multiplayer_warning: bool,
    /// HRTF-based directional audio, `options.directionalAudio`.
    pub directional_audio: bool,
    /// How often music starts, `options.music_frequency`. Vanilla applies it
    /// "while in a game world", so the menu music keeps its own pace.
    pub music_frequency: MusicFrequency,
    /// Where the now-playing toast appears, `options.musicToast`.
    pub music_toast: MusicToast,
    /// Audio device, `options.audioDevice`; empty is the system default.
    pub sound_device: String,
    /// Applied resource pack ids, lowest priority first. The built-in pack is
    /// implicit and always applied, like vanilla's `vanilla` entry.
    pub resource_packs: Vec<String>,
    /// `BackendKind::as_key()`; `auto` unless the user picked one.
    pub backend: String,
    /// Backend keys that failed to start at least once.
    pub disabled_backends: Vec<String>,
    /// The `--debug` overlay, also the Video Settings "Debug" toggle.
    pub debug: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "en_us".to_owned(),
            gui_scale: 0,
            max_fps: 120,
            vsync: true,
            fov: DEFAULT_FOV,
            // The current release's own panorama; the older sets stay
            // selectable on the Video Settings page.
            panorama_set: crate::assets::DEFAULT_PANORAMA_SET.to_owned(),
            panorama_speed: DEFAULT_PANORAMA_SPEED,
            menu_blur: 5,
            chat_delay: 0.0,
            notification_time: 1.0,
            sound_volumes: [1.0; Category::COUNT],
            subtitles: false,
            hide_splash: false,
            monochrome_logo: false,
            skip_multiplayer_warning: false,
            directional_audio: false,
            music_frequency: MusicFrequency::default(),
            music_toast: MusicToast::default(),
            sound_device: String::new(),
            resource_packs: Vec::new(),
            backend: "auto".to_owned(),
            disabled_backends: Vec::new(),
            debug: false,
        }
    }
}

pub const MAX_FPS_UNLIMITED: i32 = 260;
pub const FOV_MIN: i32 = 30;
pub const FOV_MAX: i32 = 110;
/// `Options.fov` default. 70 is the centre of the 30..110 range and the value
/// vanilla labels "Normal".
pub const DEFAULT_FOV: i32 = 70;
/// Vanilla's `Options.panoramaSpeed` default: a 0..1 multiplier, 1.0 is 100 %.
pub const DEFAULT_PANORAMA_SPEED: f32 = 1.0;
/// Chat Delay and Notification Time are vanilla's 1.21 slider ranges.
pub const CHAT_DELAY_MAX: f32 = 6.0;
pub const NOTIFICATION_TIME_MIN: f32 = 0.5;
pub const NOTIFICATION_TIME_MAX: f32 = 10.0;

/// Clamp to `min..=max` and snap to the sliders' 0.1 step.
pub fn round_tenths(value: f32, min: f32, max: f32) -> f32 {
    (value.clamp(min, max) * 10.0).round() / 10.0
}

/// Clamp to `min..=max` and snap to 0.01. The sound sliders show whole
/// percentages, and saving a 0.01 value keeps the label and `options.txt`
/// agreeing on every reopen.
pub fn round_hundredths(value: f32, min: f32, max: f32) -> f32 {
    (value.clamp(min, max) * 100.0).round() / 100.0
}

impl Settings {
    /// Read the keys this renderer implements. Saving rewrites the file with
    /// those keys only; unknown vanilla keys are dropped.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings = Self::default();
        for line in raw.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "lang" => {
                    if !value.is_empty() {
                        settings.language = value.to_owned();
                    }
                }
                "guiScale" => {
                    settings.gui_scale = value.parse().unwrap_or(0).max(0);
                }
                "maxFps" => {
                    settings.max_fps = value.parse().unwrap_or(120).clamp(10, MAX_FPS_UNLIMITED);
                }
                "enableVsync" => {
                    settings.vsync = !matches!(value, "false" | "0");
                }
                "fov" => {
                    settings.fov = value
                        .parse()
                        .unwrap_or(DEFAULT_FOV)
                        .clamp(FOV_MIN, FOV_MAX);
                }
                "panoramaSet" => {
                    if !value.is_empty() {
                        settings.panorama_set = value.to_owned();
                    }
                }
                "panoramaSpeed" => {
                    // Older saves of this renderer held degrees per second
                    // (0..3); anything above 1.0 is read as 100 %.
                    settings.panorama_speed = value
                        .parse()
                        .unwrap_or(DEFAULT_PANORAMA_SPEED)
                        .clamp(0.0, 1.0);
                }
                "menuBlur" => {
                    let value: i32 = value.parse().unwrap_or(5);
                    // Older saves stored a percentage; the option is 0..=10.
                    let blur = if value > 10 { (value + 5) / 10 } else { value };
                    settings.menu_blur = blur.clamp(0, 10);
                }
                "chatDelay" => {
                    settings.chat_delay = round_tenths(
                        value.parse::<f32>().unwrap_or(0.0),
                        0.0,
                        CHAT_DELAY_MAX,
                    );
                }
                "notificationDisplayTime" => {
                    settings.notification_time = round_tenths(
                        value.parse::<f32>().unwrap_or(1.0),
                        NOTIFICATION_TIME_MIN,
                        NOTIFICATION_TIME_MAX,
                    );
                }
                // Vanilla writes `resourcePacks:["vanilla","file/pack.zip"]`.
                // Only the stored packs are kept; the built-in pack is always
                // applied and the server/world packs do not exist here.
                "resourcePacks" => {
                    settings.resource_packs = value
                        .parse::<serde_json::Value>()
                        .ok()
                        .and_then(|json| json.as_array().cloned())
                        .map(|entries| {
                            entries
                                .iter()
                                .filter_map(|entry| entry.as_str())
                                .filter_map(|entry| {
                                    let id = entry.strip_prefix("file/").unwrap_or(entry);
                                    match id {
                                        "" | "vanilla" | "server" | "world" => None,
                                        other => Some(other.to_owned()),
                                    }
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                }
                // Vanilla's `Options.saveSoundSettings`: one line per
                // `SoundSource`, named after the category.
                _ if Category::from_key(key.trim()).is_some() => {
                    let category =
                        Category::from_key(key.trim()).expect("checked above");
                    settings.sound_volumes[category.index()] = value
                        .parse::<f32>()
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0);
                }
                "debug" => settings.debug = value == "true",
                "showSubtitles" => settings.subtitles = value == "true",
                "hideSplashTexts" => settings.hide_splash = value == "true",
                "darkMojangStudiosBackgroundColor" => {
                    settings.monochrome_logo = value == "true";
                }
                "skipMultiplayerWarning" => {
                    settings.skip_multiplayer_warning = value == "true";
                }
                "directionalAudio" => settings.directional_audio = value == "true",
                "audioDevice" => settings.sound_device = value.to_owned(),
                "musicFrequency" => {
                    if let Some(frequency) = MusicFrequency::parse(value) {
                        settings.music_frequency = frequency;
                    }
                }
                "musicToast" => {
                    if let Some(toast) = MusicToast::parse(value) {
                        settings.music_toast = toast;
                    }
                }
                "graphicsBackend" => {
                    let kind = BackendKind::from_key(value);
                    settings.backend = kind.as_key().to_owned();
                }
                "disabledBackends" => {
                    settings.disabled_backends = value
                        .split(',')
                        .filter_map(|entry| BackendKind::parse(entry.trim()).ok())
                        .filter(|kind| *kind != BackendKind::Auto)
                        .map(|kind| kind.as_key().to_owned())
                        .collect();
                    settings.disabled_backends.sort();
                    settings.disabled_backends.dedup();
                }
                _ => {}
            }
        }
        settings
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut pack_list = vec!["vanilla".to_owned()];
        for id in &self.resource_packs {
            // Built-in packs are named by id, file packs by their folder/file
            // name under `resourcepacks`, exactly as vanilla writes them.
            if id == crate::assets::pack::HIGH_CONTRAST_ID
                || id == crate::assets::pack::PROGRAMMER_ART_ID
            {
                pack_list.push(id.clone());
            } else {
                pack_list.push(format!("file/{id}"));
            }
        }
        let resource_packs = serde_json::to_string(&pack_list)
            .unwrap_or_else(|_| "[\"vanilla\"]".to_owned());
        // Vanilla's `Options.saveSoundSettings`: one line per `SoundSource`,
        // named after the category, in enum order.
        let sound_categories: String = Category::ALL
            .iter()
            .map(|category| {
                format!(
                    "{}:{:.2}\n",
                    category.key(),
                    self.sound_volumes[category.index()]
                )
            })
            .collect();
        let contents = format!(
            "guiScale:{}\nmaxFps:{}\nenableVsync:{}\nfov:{}\npanoramaSet:{}\npanoramaSpeed:{:.2}\nmenuBlur:{}\nchatDelay:{:.1}\nnotificationDisplayTime:{:.1}\nshowSubtitles:{}\nhideSplashTexts:{}\ndarkMojangStudiosBackgroundColor:{}\nskipMultiplayerWarning:{}\ndirectionalAudio:{}\naudioDevice:{}\nmusicFrequency:{}\nmusicToast:{}\n{}lang:{}\nresourcePacks:{}\ngraphicsBackend:{}\ndisabledBackends:{}\ndebug:{}\n",
            self.gui_scale,
            self.max_fps,
            self.vsync,
            self.fov,
            self.panorama_set,
            self.panorama_speed,
            self.menu_blur,
            self.chat_delay,
            self.notification_time,
            self.subtitles,
            self.hide_splash,
            self.monochrome_logo,
            self.skip_multiplayer_warning,
            self.directional_audio,
            self.sound_device,
            self.music_frequency.name(),
            self.music_toast.name(),
            sound_categories,
            self.language,
            resource_packs,
            self.backend,
            self.disabled_backends.join(","),
            self.debug
        );
        std::fs::write(path, contents).map_err(|err| format!("{}: {err}", path.display()))
    }

    pub fn vsync_label(&self, assets: &crate::assets::Assets) -> String {
        if self.vsync {
            assets.text("options.on")
        } else {
            assets.text("options.off")
        }
    }

    pub fn backend_kind(&self) -> BackendKind {
        BackendKind::from_key(&self.backend)
    }

    pub fn is_backend_disabled(&self, kind: BackendKind) -> bool {
        self.disabled_backends
            .iter()
            .any(|entry| entry == kind.as_key())
    }

    /// Remember that a backend is unusable; it disappears from Video Settings
    /// and from the automatic backend order.
    pub fn disable_backend(&mut self, kind: BackendKind) {
        if kind == BackendKind::Auto || self.is_backend_disabled(kind) {
            return;
        }
        self.disabled_backends.push(kind.as_key().to_owned());
        self.disabled_backends.sort();
        self.disabled_backends.dedup();
    }

    /// Largest GUI scale that still shows 320x240 GUI pixels.
    pub fn max_gui_scale(&self, width: u32, height: u32) -> i32 {
        crate::gui::gui_scale(width, height, 0)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("mcrender-settings-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn reads_vanilla_keys() {
        let path = temp_path("options.txt");
        std::fs::write(
            &path,
            "guiScale:3\nmaxFps:60\nenableVsync:false\nlang:de_de\nmusic:0.5\n",
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.gui_scale, 3);
        assert_eq!(settings.max_fps, 60);
        assert!(!settings.vsync);
        assert_eq!(settings.language, "de_de");
        assert_eq!(settings.backend, "auto");
        assert_eq!(MAX_FPS_UNLIMITED, 260);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn sound_categories_use_the_vanilla_keys() {
        use crate::audio::Category;

        let path = temp_path("options-sound.txt");
        std::fs::write(
            &path,
            "soundCategory_master:0.5\nsoundCategory_music:0\nsoundCategory_record:1.5\n",
        )
        .unwrap();
        let mut settings = Settings::load(&path);
        assert_eq!(settings.sound_volumes[Category::Master.index()], 0.5);
        // 0 is OFF, not a missing key.
        assert_eq!(settings.sound_volumes[Category::Music.index()], 0.0);
        // Out-of-range values are clamped, not rejected.
        assert_eq!(settings.sound_volumes[Category::Record.index()], 1.0);
        settings.sound_volumes[Category::Voice.index()] = 0.35;
        settings.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("soundCategory_master:0.50"), "{raw}");
        assert!(raw.contains("soundCategory_voice:0.35"), "{raw}");
        assert_eq!(
            Settings::load(&path).sound_volumes[Category::Voice.index()],
            0.35
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn clamps_out_of_range_values() {
        let path = temp_path("options-clamp.txt");
        std::fs::write(&path, "guiScale:-2\nmaxFps:9999\n").unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.gui_scale, 0);
        assert_eq!(settings.max_fps, MAX_FPS_UNLIMITED);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn backend_keys_round_trip() {
        let path = temp_path("options-backend.txt");
        let mut settings = Settings::default();
        settings.backend = "gl2".to_owned();
        settings.disable_backend(BackendKind::Vulkan);
        settings.disable_backend(BackendKind::Dx12);
        settings.save(&path).unwrap();

        let loaded = Settings::load(&path);
        assert_eq!(loaded.backend, "gl2");
        assert_eq!(loaded.backend_kind(), BackendKind::Gl2);
        assert_eq!(loaded.disabled_backends, vec!["d3d12", "vulkan"]);
        std::fs::remove_file(&path).ok();
    }

        #[test]
    fn resource_packs_use_the_vanilla_key() {
        let path = temp_path("options-packs.txt");
        std::fs::write(
            &path,
            "resourcePacks:[\"vanilla\",\"file/Fresh.zip\",\"server\"]\n",
        )
        .unwrap();
        let mut settings = Settings::load(&path);
        assert_eq!(settings.resource_packs, vec!["Fresh.zip".to_owned()]);
        settings.resource_packs.push("Faithful.zip".to_owned());
        settings.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("resourcePacks:[\"vanilla\",\"file/Fresh.zip\",\"file/Faithful.zip\"]"));
        // Built-in packs are written by id, like vanilla, so the Accessibility
        // toggle and the pack list see the same entry.
        settings.resource_packs.push("high_contrast".to_owned());
        settings.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"file/Faithful.zip\",\"high_contrast\"]"));
        assert_eq!(
            Settings::load(&path).resource_packs,
            vec![
                "Fresh.zip".to_owned(),
                "Faithful.zip".to_owned(),
                "high_contrast".to_owned()
            ]
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn panorama_keys_round_trip() {
        let path = temp_path("options-panorama.txt");
        let mut settings = Settings::default();
        settings.fov = 110;
        settings.panorama_set = "1.21.1".to_owned();
        settings.panorama_speed = 0.5;
        settings.menu_blur = 7;
        settings.debug = true;
        settings.chat_delay = 3.5;
        settings.notification_time = 1.5;
        settings.subtitles = true;
        settings.directional_audio = true;
        settings.music_frequency = MusicFrequency::Constant;
        settings.music_toast = MusicToast::PauseMenuAndToast;
        settings.sound_device = "OpenAL Soft on Headphones".to_owned();
        settings.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("showSubtitles:true"), "{raw}");
        assert!(raw.contains("musicFrequency:CONSTANT"), "{raw}");
        assert!(raw.contains("musicToast:pause_and_toast"), "{raw}");
        assert!(raw.contains("audioDevice:OpenAL Soft on Headphones"), "{raw}");

        let loaded = Settings::load(&path);
        assert_eq!(loaded.fov, 110);
        assert_eq!(loaded.panorama_set, "1.21.1");
        assert_eq!(loaded.panorama_speed, 0.5);
        assert_eq!(loaded.menu_blur, 7);
        assert!(loaded.debug);
        assert_eq!(loaded.chat_delay, 3.5);
        assert_eq!(loaded.notification_time, 1.5);
        assert!(loaded.subtitles);
        assert!(loaded.directional_audio);
        assert_eq!(loaded.music_frequency, MusicFrequency::Constant);
        assert_eq!(loaded.music_toast, MusicToast::PauseMenuAndToast);
        assert_eq!(loaded.sound_device, "OpenAL Soft on Headphones");
        std::fs::remove_file(&path).ok();
    }

}
