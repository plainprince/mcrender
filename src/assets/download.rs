//! First-launch download of the vanilla asset set straight from Mojang.
//!
//! The renderer ships no Mojang art. On the first start it resolves the
//! version manifest, the current release's client jar and that version's asset
//! index and writes the same layout the game uses in its own asset directory:
//!
//! ```text
//! assets/minecraft/
//!   textures/font/ascii.png ...      (from the client jar)
//!   textures/gui/sprites/widget/     (from the client jar)
//!   textures/gui/title/background/   (from the asset index)
//!   lang/*.json                      (from the asset index)
//!   font/unifont*.zip                (from the asset index)
//!   pack.mcmeta                      (from the asset index; language names)
//!   texts/splashes.txt               (from the client jar)
//! assets/high_contrast/, assets/programmer_art/
//!   (the built-in packs, unpacked from the index's resourcepack zips)
//! ```
//!
//! `assets/.version` records which game version the tree came from. A tree
//! built by another version is dropped and rebuilt, so locales the new version
//! no longer ships cannot linger in the language list and files it moved
//! (1.20.1's `gui/widgets.png` sheet, now `gui/sprites/widget/button*.png`)
//! cannot be half old, half new.
//!
//! Menu chrome (`menu_background`, `menu_list_background`, the two separators)
//! and the extra panorama sets are taken from the newest installed game
//! versions that still publish them, exactly like a launcher would.
//!
//! Everything is downloaded once and kept: a start with a complete asset tree
//! does no network I/O at all.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The game version whose art and translations this renderer draws: the latest
/// release, so the menus show the same textures and strings as the game whose
/// layouts they copy.
pub const VERSION: &str = "26.3";

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const OBJECT_URL: &str = "https://resources.download.minecraft.net";

/// Newest first: menu chrome and panorama sets are taken from the first
/// version that still publishes them.
const MODERN_VERSIONS: [&str; 3] = ["26.3", "1.21.4", "1.21.1"];
/// Extra title panoramas offered by the Video Settings page, on top of the
/// current release's own set.
const PANORAMA_VERSIONS: [&str; 2] = ["1.20.1", "1.21.1"];

/// Files read out of the client jar, relative to the jar's `assets/minecraft`.
///
/// The widget art moved out of 1.20.1's `gui/widgets.png` and `gui/slider.png`
/// sheets into one file per sprite under `gui/sprites/`; the pack screen's
/// arrows are `gui/sprites/transferable_list/`, one 32x32 cell each.
const JAR_FILES: [&str; 48] = [
    "textures/font/ascii.png",
    "textures/font/accented.png",
    "textures/font/nonlatin_european.png",
    "font/default.json",
    "font/include/default.json",
    "font/include/space.json",
    "textures/gui/sprites/widget/button.png",
    "textures/gui/sprites/widget/button_highlighted.png",
    "textures/gui/sprites/widget/button_disabled.png",
    "textures/gui/sprites/widget/slider.png",
    "textures/gui/sprites/widget/slider_handle.png",
    "textures/gui/sprites/widget/slider_handle_highlighted.png",
    "textures/gui/sprites/widget/scroller.png",
    "textures/gui/sprites/widget/scroller_background.png",
    "textures/gui/sprites/transferable_list/select.png",
    "textures/gui/sprites/transferable_list/select_highlighted.png",
    "textures/gui/sprites/transferable_list/unselect.png",
    "textures/gui/sprites/transferable_list/unselect_highlighted.png",
    "textures/gui/sprites/transferable_list/move_up.png",
    "textures/gui/sprites/transferable_list/move_up_highlighted.png",
    "textures/gui/sprites/transferable_list/move_down.png",
    "textures/gui/sprites/transferable_list/move_down_highlighted.png",
    "textures/gui/sprites/tooltip/background.png",
    "textures/gui/sprites/tooltip/frame.png",
    "textures/misc/unknown_pack.png",
    // The world-creation screens draw item icons: `container/slot` frames the
    // superflat layer and preset rows, and the block/item sprites fill them.
    "textures/gui/sprites/container/slot.png",
    "textures/block/grass_block_side.png",
    // The cubes in the layer, preset and data-pack rows need each block's top
    // sprite as well.
    "textures/block/grass_block_top.png",
    "textures/block/sandstone_top.png",
    "textures/block/dirt.png",
    "textures/block/bedrock.png",
    "textures/block/stone.png",
    "textures/block/deepslate.png",
    "textures/block/gravel.png",
    "textures/block/water_still.png",
    "textures/block/snow.png",
    "textures/block/sandstone.png",
    "textures/block/sand.png",
    "textures/block/cobblestone.png",
    "textures/block/short_grass.png",
    "textures/item/water_bucket.png",
    "textures/item/feather.png",
    "textures/item/redstone.png",
    "textures/item/barrier.png",
    "textures/gui/title/minecraft.png",
    "textures/gui/title/edition.png",
    "texts/splashes.txt",
    // The default locale ships in the jar, not in the asset index.
    "lang/en_us.json",
];

/// Built-in resource packs, stored as zips in the asset index.
const BUILTIN_PACKS: [&str; 2] = ["high_contrast", "programmer_art"];

/// 26.3's unicode font ships through the asset index, not the client jar: the
/// jar's `font/include/unifont.json` is an empty stub, and the provider JSON
/// plus the GNU Unifont hex archives it names are index objects. Without them
/// the languages that need the unicode font (CJK, Hangul, Arabic, Thai) cannot
/// draw any of their text.
const FONT_OBJECTS: [&str; 4] = [
    "minecraft/font/include/unifont.json",
    "minecraft/font/unifont.zip",
    "minecraft/font/unifont_jp.zip",
    "minecraft/font/unifont_pua.zip",
];

/// Titles likely to be present on disk after a normal start. If any is
/// missing, the boot screen downloads (or repairs) the whole set.
const REQUIRED: [&str; 40] = [
    "assets/minecraft/textures/font/ascii.png",
    "assets/minecraft/textures/gui/sprites/widget/button.png",
    "assets/minecraft/textures/gui/sprites/widget/button_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/slider_handle.png",
    "assets/minecraft/textures/gui/sprites/transferable_list/select.png",
    "assets/minecraft/textures/gui/menu_list_background.png",
    "assets/minecraft/textures/gui/title/background/panorama_0.png",
    "assets/minecraft/texts/splashes.txt",
    "assets/minecraft/lang/en_us.json",
    "assets/minecraft/sounds.json",
    "assets/minecraft/sounds/random/click_stereo.ogg",
    "assets/high_contrast/pack.mcmeta",
    "assets/programmer_art/pack.mcmeta",
    "assets/minecraft/textures/gui/sprites/widget/tab.png",
    "assets/minecraft/textures/gui/sprites/widget/tab_selected.png",
    "assets/minecraft/textures/gui/sprites/widget/tab_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/tab_selected_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/text_field.png",
    "assets/minecraft/textures/gui/sprites/widget/text_field_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/checkbox.png",
    "assets/minecraft/textures/gui/sprites/widget/checkbox_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/checkbox_selected.png",
    "assets/minecraft/textures/gui/sprites/widget/checkbox_selected_highlighted.png",
    "assets/minecraft/textures/gui/sprites/widget/scroller.png",
    // Icons for the superflat layer rows, the preset rows and the data-pack
    // list. Without them the build downloads (or repairs) the whole set.
    "assets/minecraft/textures/gui/sprites/container/slot.png",
    "assets/minecraft/textures/block/dirt.png",
    "assets/minecraft/textures/block/grass_block_top.png",
    "assets/minecraft/textures/block/sandstone_top.png",
    "assets/minecraft/textures/gui/sprites/widget/scroller_background.png",
    "assets/minecraft/textures/gui/sprites/friends/friends.png",
    "assets/minecraft/textures/gui/sprites/icon/language.png",
    "assets/minecraft/textures/gui/sprites/icon/accessibility.png",
    "assets/minecraft/textures/gui/sprites/icon/trial_available.png",
    "assets/minecraft/textures/gui/sprites/tooltip/background.png",
    "assets/minecraft/textures/gui/sprites/tooltip/frame.png",
    // The unicode font's provider JSON and hex archives (see [`FONT_OBJECTS`]).
    "assets/minecraft/font/include/unifont.json",
    "assets/minecraft/font/unifont.zip",
    "assets/minecraft/font/unifont_jp.zip",
    "assets/minecraft/font/unifont_pua.zip",
    // 26.3's language names and regions.
    "assets/minecraft/pack.mcmeta",
];

/// True when the asset tree this renderer needs is on disk *and* came from
/// [`VERSION`]: a tree from an older game has art and locales the screens no
/// longer use, so it is rebuilt rather than reused.
pub fn installed(root: &Path) -> bool {
    version_matches(root) && REQUIRED.iter().all(|path| root.join(path).is_file())
}

/// `assets/.version`: the game version the extracted tree came from.
fn version_marker(root: &Path) -> PathBuf {
    root.join("assets/.version")
}

fn version_matches(root: &Path) -> bool {
    std::fs::read_to_string(version_marker(root))
        .map(|version| version.trim() == VERSION)
        .unwrap_or(false)
}

/// One progress sample handed to the loading screen.
#[derive(Clone, Debug)]
pub struct Progress {
    /// What the downloader is doing, e.g. "Downloading assets".
    pub stage: String,
    /// The current file or version, shown under the progress bar.
    pub message: String,
    pub done: u64,
    pub total: u64,
    pub files_done: u32,
    pub files_total: u32,
    /// The asset tree is complete; the app can load it.
    pub finished: bool,
    pub failed: Option<String>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            stage: "Downloading Assets".to_owned(),
            message: String::new(),
            done: 0,
            total: 1,
            files_done: 0,
            files_total: 0,
            finished: false,
            failed: None,
        }
    }
}

impl Progress {
    /// 0..=1, for the loading bar.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

/// Download synchronously, for headless screenshot runs where there is no
/// window to show the boot screen on. Progress is reported on stderr.
pub fn install_blocking(root: &Path, force: bool) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut reporter = Reporter {
        tx,
        progress: Progress::default(),
        last_send: Instant::now(),
    };
    let result = run(root, force, &mut reporter);
    drop(reporter);
    if let Some(last) = rx.try_iter().last() {
        eprintln!(
            "[assets] {} ({} / {} files)",
            last.message, last.files_done, last.files_total
        );
    }
    result
}

/// Start the download on a worker thread. The receiver yields progress until
/// a `finished` or `failed` sample arrives.
pub fn start(root: PathBuf, force: bool) -> Receiver<Progress> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reporter = Reporter {
            tx,
            progress: Progress::default(),
            last_send: Instant::now(),
        };
        reporter.send();
        if let Err(err) = run(&root, force, &mut reporter) {
            reporter.progress.failed = Some(err);
            reporter.send();
        }
    });
    rx
}

struct Reporter {
    tx: Sender<Progress>,
    progress: Progress,
    /// When progress was last published; streaming would otherwise flood the
    /// UI thread with one message per read.
    last_send: Instant,
}

impl Reporter {
    fn send(&self) {
        let _ = self.tx.send(self.progress.clone());
    }

    fn stage(&mut self, stage: &str, message: impl Into<String>) {
        self.progress.stage = stage.to_owned();
        self.progress.message = message.into();
        self.send();
    }

    fn message(&mut self, message: impl Into<String>) {
        self.progress.message = message.into();
        self.send();
    }

    fn set_totals(&mut self, total: u64, files: u32) {
        self.progress.total = total.max(1);
        self.progress.files_total = files;
        self.send();
    }

    fn advance(&mut self, bytes: u64) {
        self.progress.done = self.progress.done.saturating_add(bytes);
        self.progress.files_done += 1;
        self.send();
    }

    /// Add bytes that were just written to disk and publish at most every
    /// 80 ms, so the boot bar moves while a 40 MB jar is streaming in.
    fn streamed(&mut self, bytes: u64) {
        self.progress.done = self.progress.done.saturating_add(bytes);
        if self.last_send.elapsed() >= Duration::from_millis(80) {
            self.last_send = Instant::now();
            self.send();
        }
    }
}

/// ureq caps a body at 10 MiB by default; the client jar is larger.
const MAX_BODY: u64 = 512 * 1024 * 1024;

fn get_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut response = agent.get(url).call().map_err(|err| format!("{url}: {err}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|err| format!("{url}: {err}"))
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, String> {
    let body = get_bytes(agent, url)?;
    serde_json::from_slice(&body).map_err(|err| format!("{url}: {err}"))
}

/// Objects in the index that provide a sound name: `<name>.ogg` and the
/// numbered variants vanilla's `SoundPool` also loads.
fn sound_objects(
    index_objects: &HashMap<String, (String, u64)>,
    name: &str,
) -> Vec<String> {
    let mut keys = Vec::new();
    for suffix in std::iter::once(String::new()).chain((1..=3).map(|i| i.to_string())) {
        let key = format!("minecraft/sounds/{name}{suffix}.ogg");
        if index_objects.contains_key(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Stream one URL into `dest` and report the bytes as they arrive.
fn stream_to(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    reporter: &mut Reporter,
) -> Result<u64, String> {
    let response = agent.get(url).call().map_err(|err| format!("{url}: {err}"))?;
    let mut body = response.into_body();
    let config = body.with_config().limit(MAX_BODY);
    let mut reader = config.reader();
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|err| format!("{}: {err}", part.display()))?;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|err| format!("{url}: {err}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(|err| format!("{}: {err}", part.display()))?;
        total += read as u64;
        reporter.streamed(read as u64);
    }
    drop(file);
    fs::rename(&part, dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    Ok(total)
}

enum Task {
    /// Download the client jar into the cache.
    Jar {
        url: String,
        size: u64,
        dest: PathBuf,
    },
    /// Write the files this renderer reads out of the cached jar.
    JarEntries,
    /// An asset-index object written to `dest`.
    Object {
        hash: String,
        size: u64,
        dest: PathBuf,
    },
    /// A built-in pack zip, unpacked into `dest`.
    Pack {
        hash: String,
        size: u64,
        dest: PathBuf,
    },
    /// A modern client jar, read only for the 1.20.5+ menu chrome.
    ModernChrome {
        version: String,
        url: String,
        size: u64,
    },
    /// A modern built-in pack zip, overlaid onto the 1.20.1 pack with its
    /// current chrome art.
    PackChrome {
        pack: String,
        hash: String,
        size: u64,
    },
}

impl Task {
    fn size(&self) -> u64 {
        match self {
            Self::Jar { size, .. }
            | Self::Object { size, .. }
            | Self::Pack { size, .. }
            | Self::ModernChrome { size, .. }
            | Self::PackChrome { size, .. } => *size,
            Self::JarEntries => 0,
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into()
}

fn version_url(manifest: &Value, id: &str) -> Option<String> {
    manifest["versions"]
        .as_array()?
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .and_then(|entry| entry["url"].as_str())
        .map(str::to_owned)
}

fn object_url(hash: &str) -> String {
    format!("{OBJECT_URL}/{}/{}", &hash[..2], hash)
}

/// `name -> (sha1, size)` for every object in an asset index.
fn objects(index: &Value) -> HashMap<String, (String, u64)> {
    let mut map = HashMap::new();
    let Some(entries) = index["objects"].as_object() else {
        return map;
    };
    for (name, entry) in entries {
        let (Some(hash), Some(size)) = (
            entry["hash"].as_str(),
            entry["size"].as_u64(),
        ) else {
            continue;
        };
        map.insert(name.clone(), (hash.to_owned(), size));
    }
    map
}

fn extract_all(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|err| format!("{}: {err}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
    fs::create_dir_all(dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| err.to_string())?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let target = dest.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|err| format!("{}: {err}", target.display()))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let mut out =
            File::create(&target).map_err(|err| format!("{}: {err}", target.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("{}: {err}", target.display()))?;
    }
    Ok(())
}

fn run(root: &Path, force: bool, reporter: &mut Reporter) -> Result<(), String> {
    let cache = root.join(".mcrender-cache");
    fs::create_dir_all(&cache).map_err(|err| format!("{}: {err}", cache.display()))?;
    let agent = agent();

    // Rebuild rather than patch when the tree came from another game version:
    // the language list is "every file in lang/", so a locale the new version
    // dropped would otherwise stay on screen, and the extracted art would be a
    // mix of both versions.
    if force || !version_matches(root) {
        for dir in [
            "assets/minecraft",
            "assets/high_contrast",
            "assets/programmer_art",
        ] {
            let path = root.join(dir);
            if path.exists() {
                fs::remove_dir_all(&path)
                    .map_err(|err| format!("{}: {err}", path.display()))?;
            }
        }
    }

    reporter.stage("Contacting Mojang", "Reading the version manifest");
    let manifest = get_json(&agent, MANIFEST_URL)?;
    let version_json_url =
        version_url(&manifest, VERSION).ok_or_else(|| format!("{VERSION} is not in the manifest"))?;
    let version = get_json(&agent, &version_json_url)?;

    let client_url = version["downloads"]["client"]["url"]
        .as_str()
        .ok_or("the version manifest has no client download")?
        .to_owned();
    let client_size = version["downloads"]["client"]["size"].as_u64().unwrap_or(0);
    let index_url = version["assetIndex"]["url"]
        .as_str()
        .ok_or("the version manifest has no asset index")?
        .to_owned();
    let index = get_json(&agent, &index_url)?;
    let index_objects = objects(&index);

    // Menu chrome and extra panoramas come from newer versions; fetch their
    // indexes now so the task list (and the progress total) is known up front.
    struct Modern {
        id: String,
        client: Option<(String, u64)>,
        objects: HashMap<String, (String, u64)>,
    }
    let mut modern: Vec<Modern> = Vec::new();
    for id in MODERN_VERSIONS {
        let Some(url) = version_url(&manifest, id) else {
            continue;
        };
        let Ok(json) = get_json(&agent, &url) else {
            continue;
        };
        let Some(index_url) = json["assetIndex"]["url"].as_str() else {
            continue;
        };
        let client = json["downloads"]["client"]["url"].as_str().map(|url| {
            (
                url.to_owned(),
                json["downloads"]["client"]["size"].as_u64().unwrap_or(0),
            )
        });
        if let Ok(index) = get_json(&agent, index_url) {
            modern.push(Modern {
                id: id.to_owned(),
                client,
                objects: objects(&index),
            });
        }
    }

    let mut tasks: Vec<Task> = Vec::new();
    let jar_path = cache.join(format!("client-{VERSION}.jar"));
    tasks.push(Task::Jar {
        url: client_url,
        size: client_size,
        dest: jar_path.clone(),
    });
    tasks.push(Task::JarEntries);

    // Title panorama and overlay.
    for face in 0..6 {
        let key = format!("minecraft/textures/gui/title/background/panorama_{face}.png");
        if let Some((hash, size)) = index_objects.get(&key) {
            tasks.push(Task::Object {
                hash: hash.clone(),
                size: *size,
                dest: root.join("assets").join(&key),
            });
        }
    }
    let overlay = "minecraft/textures/gui/title/background/panorama_overlay.png";
    if let Some((hash, size)) = index_objects.get(overlay) {
        tasks.push(Task::Object {
            hash: hash.clone(),
            size: *size,
            dest: root.join("assets").join(overlay),
        });
    }

    // Every locale ships through the asset index, not the client jar.
    let mut languages: Vec<&String> = index_objects
        .keys()
        .filter(|name| name.starts_with("minecraft/lang/") && name.ends_with(".json"))
        .collect();
    languages.sort();
    for key in languages {
        let dest = root.join("assets").join(key);
        if let Some((hash, size)) = index_objects.get(key) {
            tasks.push(Task::Object {
                hash: hash.clone(),
                size: *size,
                dest,
            });
        }
    }

    // The vanilla pack's metadata section carries 26.3's language names and
    // regions (its `language` object), the list the Language screen shows.
    if let Some((hash, size)) = index_objects.get("pack.mcmeta") {
        tasks.push(Task::Object {
            hash: hash.clone(),
            size: *size,
            dest: root.join("assets/minecraft/pack.mcmeta"),
        });
    }

    // 26.3's unifont: the provider JSON and the hex archives are index
    // objects, so they are fetched here rather than out of the jar.
    for key in FONT_OBJECTS {
        let Some((hash, size)) = index_objects.get(key) else {
            continue;
        };
        tasks.push(Task::Object {
            hash: hash.clone(),
            size: *size,
            dest: root.join("assets").join(key),
        });
    }

    // The menu's sounds: `sounds.json` plus every file the events it plays
    // name. Only the button click and the `music/menu` tracks are wanted;
    // resolving them through the registry keeps the list Mo jang's, not ours.
    let sounds = index_objects
        .get("minecraft/sounds.json")
        .cloned()
        .map(|(hash, size)| {
            tasks.push(Task::Object {
                hash: hash.clone(),
                size,
                dest: root.join("assets/minecraft/sounds.json"),
            });
            // Read the registry now: the file tasks below come from it.
            get_bytes(&agent, &object_url(&hash))
                .map(|bytes| crate::audio::menu_sound_names(&bytes))
                .unwrap_or_default()
        })
        .unwrap_or_default();
    for name in sounds {
        for key in sound_objects(&index_objects, &name) {
            let (hash, size) = &index_objects[&key];
            tasks.push(Task::Object {
                hash: hash.clone(),
                size: *size,
                dest: root.join("assets").join(&key),
            });
        }
    }

    // Built-in packs: unpack the index's zips into `assets/<id>/`.
    let mut pack_tasks: Vec<(String, PathBuf, u64)> = Vec::new();
    for pack in BUILTIN_PACKS {
        let key = format!("minecraft/resourcepacks/{pack}.zip");
        let Some((hash, size)) = index_objects.get(&key) else {
            continue;
        };
        let dest = root.join("assets").join(pack);
        tasks.push(Task::Pack {
            hash: hash.clone(),
            size: *size,
            dest: dest.clone(),
        });
        pack_tasks.push((pack.to_owned(), dest, *size));
    }

    // Modern menu chrome (the 1.20.5+ list wash and separators) lives in the
    // client jar, not in the asset index. Read it from the newest published
    // version and drop that jar again: only four small files are wanted.
    if let Some(source) = modern.iter().find(|modern| modern.client.is_some()) {
        let (url, size) = source.client.clone().expect("client jar");
        tasks.push(Task::ModernChrome {
            version: source.id.clone(),
            url,
            size,
        });
        // The built-in packs bring their own colours for the same files
        // (High Contrast's opaque black), so overlay each pack's own art from
        // its current zip.
        for pack in BUILTIN_PACKS {
            let key = format!("minecraft/resourcepacks/{pack}.zip");
            let source = modern
                .iter()
                .find_map(|modern| modern.objects.get(&key));
            if let Some((hash, size)) = source {
                tasks.push(Task::PackChrome {
                    pack: pack.to_owned(),
                    hash: hash.clone(),
                    size: *size,
                });
            }
        }
    }

    // Extra panorama sets live in subdirectories so 1.20.1 stays the default.
    for id in PANORAMA_VERSIONS {
        let Some(modern) = modern.iter().find(|modern| modern.id == id) else {
            continue;
        };
        let objects = &modern.objects;
        let complete = (0..6).all(|face| {
            objects.contains_key(&format!(
                "minecraft/textures/gui/title/background/panorama_{face}.png"
            ))
        });
        if !complete {
            continue;
        }
        for face in 0..6 {
            let key = format!("minecraft/textures/gui/title/background/panorama_{face}.png");
            let (hash, size) = &objects[&key];
            tasks.push(Task::Object {
                hash: hash.clone(),
                size: *size,
                dest: root
                    .join("assets/minecraft/textures/gui/title/background")
                    .join(id)
                    .join(format!("panorama_{face}.png")),
            });
        }
    }

    let total: u64 = tasks.iter().map(Task::size).sum();
    reporter.set_totals(total, tasks.len() as u32);
    reporter.stage("Downloading Assets", format!("Minecraft {VERSION}"));

    for (index, task) in tasks.into_iter().enumerate() {
        match task {
            Task::Jar { url, size, dest } => {
                let cached = dest
                    .metadata()
                    .map(|meta| meta.len() == size && size > 0)
                    .unwrap_or(false);
                if !force && cached {
                    reporter.advance(size);
                    continue;
                }
                reporter.message("Downloading the Minecraft client jar");
                let got = stream_to(&agent, &url, &dest, reporter)?;
                reporter.advance(size.saturating_sub(got));
            }
            Task::JarEntries => {
                reporter.message("Extracting client textures");
                if !jar_path.is_file() {
                    return Err(format!("{} is missing", jar_path.display()));
                }
                extract_jar(&jar_path, root)?;
                reporter.advance(0);
            }
            Task::Object { hash, size, dest } => {
                // A file of the wrong size is not the object (an older tree's
                // empty `font/include/unifont.json` stub, for instance), so it
                // is fetched again instead of being kept.
                if !force && dest.metadata().map(|meta| meta.len() == size).unwrap_or(false) {
                    reporter.advance(size);
                    continue;
                }
                reporter.message(format!(
                    "Downloading {}/{}",
                    index + 1,
                    reporter.progress.files_total
                ));
                let got = stream_to(&agent, &object_url(&hash), &dest, reporter)?;
                reporter.advance(size.saturating_sub(got));
            }
            Task::Pack { hash, size, dest } => {
                if force {
                    let _ = fs::remove_dir_all(&dest);
                }
                let zip_path = cache.join(format!("{hash}.zip"));
                if force || !zip_path.is_file() {
                    reporter.message("Downloading built-in resource packs");
                    let got = stream_to(&agent, &object_url(&hash), &zip_path, reporter)?;
                    reporter.streamed(0);
                    if got < size {
                        reporter.advance(size - got);
                    }
                }
                extract_all(&zip_path, &dest)?;
                reporter.advance(size);
            }
            Task::ModernChrome { version, url, size } => {
                let gui = root.join("assets/minecraft/textures/gui");
                let complete = CHROME_NAMES.iter().all(|name| gui.join(name).is_file());
                if !force && complete {
                    reporter.advance(size);
                    continue;
                }
                reporter.message(format!("Reading Minecraft {version} menu textures"));
                let jar = cache.join(format!("client-{version}.jar"));
                if force || !jar.is_file() {
                    let got = stream_to(&agent, &url, &jar, reporter)?;
                    if got < size {
                        reporter.advance(size - got);
                    }
                }
                extract_chrome(&jar, &gui)?;
                // Only the chrome was needed; keep the cache small. The current
                // release's jar is also the base tree's cache, so it stays.
                if jar != jar_path {
                    let _ = fs::remove_file(&jar);
                }
                reporter.advance(size);
            }
            Task::PackChrome { pack, hash, size } => {
                reporter.message(format!("Patching the {pack} pack"));
                let zip_path = cache.join(format!("{hash}.zip"));
                if force || !zip_path.is_file() {
                    let got = stream_to(&agent, &object_url(&hash), &zip_path, reporter)?;
                    if got < size {
                        reporter.advance(size - got);
                    }
                }
                overlay_pack_chrome(
                    &zip_path,
                    &root.join("assets").join(&pack).join("assets/minecraft/textures/gui"),
                )?;
                reporter.advance(size);
            }
        }
    }
    let marker = version_marker(root);
    fs::write(&marker, VERSION).map_err(|err| format!("{}: {err}", marker.display()))?;
    reporter.stage("Finishing", "Preparing the menu");
    reporter.progress.done = reporter.progress.total;
    reporter.progress.finished = true;
    reporter.send();
    Ok(())
}

/// Menu chrome names, relative to `assets/minecraft/textures/gui`.
const CHROME_NAMES: [&str; 18] = [
    "menu_background.png",
    "menu_list_background.png",
    "header_separator.png",
    "footer_separator.png",
    "sprites/widget/tab.png",
    "sprites/widget/tab_selected.png",
    "sprites/widget/tab_highlighted.png",
    "sprites/widget/tab_selected_highlighted.png",
    "sprites/widget/text_field.png",
    "sprites/widget/text_field_highlighted.png",
    "sprites/widget/checkbox.png",
    "sprites/widget/checkbox_highlighted.png",
    "sprites/widget/checkbox_selected.png",
    "sprites/widget/checkbox_selected_highlighted.png",
    // 26.3 title screen icon buttons: the friends list, language and
    // accessibility sprites sit on standard 20x20 buttons.
    "sprites/friends/friends.png",
    "sprites/icon/language.png",
    "sprites/icon/accessibility.png",
    // The Realms button's animated 8x8 diamond (`icon/trial_available`).
    "sprites/icon/trial_available.png",
];

fn extract_chrome(jar: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = File::open(jar).map_err(|err| format!("{}: {err}", jar.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
    fs::create_dir_all(dest_dir).map_err(|err| format!("{}: {err}", dest_dir.display()))?;
    let mut found = 0;
    for name in CHROME_NAMES {
        let entry = format!("assets/minecraft/textures/gui/{name}");
        let Ok(mut file) = archive.by_name(&entry) else {
            continue;
        };
        let dest = dest_dir.join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let mut out = File::create(&dest).map_err(|err| format!("{}: {err}", dest.display()))?;
        std::io::copy(&mut file, &mut out).map_err(|err| format!("{}: {err}", dest.display()))?;
        found += 1;
    }
    if found == 0 {
        return Err(format!("{} has no menu chrome", jar.display()));
    }
    Ok(())
}

/// Copy a modern pack's own chrome art over the 1.20.1 unpack, so the built-in
/// High Contrast pack keeps its opaque-black sections.
fn overlay_pack_chrome(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|err| format!("{}: {err}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
    fs::create_dir_all(dest_dir).map_err(|err| format!("{}: {err}", dest_dir.display()))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| err.to_string())?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let Some(path) = name.to_str() else {
            continue;
        };
        let Some(chrome) = CHROME_NAMES.iter().find(|chrome| path.ends_with(**chrome)) else {
            continue;
        };
        let dest = dest_dir.join(chrome);
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = File::create(&dest).map_err(|err| format!("{}: {err}", dest.display()))?;
        std::io::copy(&mut entry, &mut out).map_err(|err| format!("{}: {err}", dest.display()))?;
    }
    Ok(())
}

/// Copy the files this renderer needs out of the client jar. `pack.png` sits
/// beside `assets/` in the jar but at the built-in pack's root here.
fn extract_jar(jar: &Path, root: &Path) -> Result<(), String> {
    let file = File::open(jar).map_err(|err| format!("{}: {err}", jar.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
    for name in JAR_FILES {
        let mut entry = archive
            .by_name(&format!("assets/minecraft/{name}"))
            .map_err(|err| format!("assets/minecraft/{name}: {err}"))?;
        let dest = root.join("assets/minecraft").join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let mut out = File::create(&dest).map_err(|err| format!("{}: {err}", dest.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("{}: {err}", dest.display()))?;
    }
    let mut icon = archive
        .by_name("pack.png")
        .map_err(|err| format!("pack.png: {err}"))?;
    let dest = root.join("assets/minecraft/pack.png");
    let mut out = File::create(&dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    std::io::copy(&mut icon, &mut out).map_err(|err| format!("{}: {err}", dest.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_clamped_and_empty_totals_stay_at_zero() {
        let mut progress = Progress::default();
        assert_eq!(progress.fraction(), 0.0);
        progress.total = 200;
        progress.done = 50;
        assert_eq!(progress.fraction(), 0.25);
        progress.done = 400;
        assert_eq!(progress.fraction(), 1.0);
    }

    #[test]
    fn asset_urls_follow_the_objects_layout() {
        assert_eq!(
            object_url("0123456789abcdef"),
            "https://resources.download.minecraft.net/01/0123456789abcdef"
        );
    }

    #[test]
    fn incomplete_asset_tree_needs_the_downloader() {
        let root = std::env::temp_dir().join("mcrender-download-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(!installed(&root));
        let _ = std::fs::remove_dir_all(&root);
    }
}
