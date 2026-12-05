//! Resource packs: read-only views of a folder or a zip archive.
//!
//! A pack is only a byte source plus the metadata from its `pack.mcmeta`.
//! Which pack provides a given file, and decoding it, is the texture manager's
//! job. Archive packs keep their central directory open in a `Mutex` (the file
//! handle, not the file contents), so a lookup is one hash table hit and one
//! inflate instead of re-opening the zip. Every read is cached upstream by
//! [`crate::assets::texture::TextureManager`], so a pack is normally read once
//! per texture for the lifetime of the applied stack.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::assets::Texture;

/// Resource path prefix inside a pack.
const ROOT: &str = "assets/minecraft/";

/// Id of the built-in High Contrast pack. Vanilla links the Accessibility
/// setting of the same name to this pack, so it is stored in `options.txt`
/// under exactly this name.
pub const HIGH_CONTRAST_ID: &str = "high_contrast";
/// Id of the built-in Programmer Art pack.
pub const PROGRAMMER_ART_ID: &str = "programmer_art";
/// Built-in pack ids and their name keys, in the order vanilla lists them in
/// `Available`. 1.20.1 has no description keys for either pack.
const BUILTIN_PACKS: [(&str, &str); 2] = [
    (HIGH_CONTRAST_ID, "resourcePack.high_contrast.name"),
    (PROGRAMMER_ART_ID, "resourcePack.programmer_art.name"),
];

pub struct Pack {
    /// Stable id: the folder/file name, or `vanilla`.
    pub id: String,
    /// Name shown in the list: the folder/file name, like vanilla's
    /// `Pack.getName()`.
    pub title: String,
    /// `pack.mcmeta` description.
    pub description: String,
    /// Built-in packs take their name and description from the language files
    /// instead of a `pack.mcmeta`.
    pub name_key: Option<&'static str>,
    pub description_key: Option<&'static str>,
    /// `pack.png`, if the pack ships one.
    pub icon: Option<Arc<Texture>>,
    /// True when `pack.mcmeta` is missing or unreadable, which is what vanilla
    /// paints the red warning bar for.
    pub incompatible: bool,
    /// One of the game's own packs (`PackSource.BUILTIN`): the list decorates
    /// their description with the source name, "... (built-in)".
    pub builtin: bool,
    source: Source,
}

enum Source {
    Directory {
        /// Folder that contains `assets/minecraft`.
        root: PathBuf,
        /// `root/assets/minecraft`.
        assets: PathBuf,
    },
    Zip {
        archive: Mutex<zip::ZipArchive<File>>,
    },
}

impl Pack {
    /// The built-in pack, read straight from `assets/minecraft`.
    pub fn vanilla(root: &Path) -> Arc<Self> {
        let mut pack = Self {
            id: "vanilla".to_owned(),
            title: "Default".to_owned(),
            description: String::new(),
            name_key: Some("resourcePack.vanilla.name"),
            description_key: Some("resourcePack.vanilla.description"),
            icon: None,
            incompatible: false,
            builtin: true,
            source: Source::Directory {
                root: root.to_path_buf(),
                assets: root.to_path_buf(),
            },
        };
        // The list shows the pack icon; vanilla ships `pack.png` beside
        // `assets/` in the client jar.
        pack.load_icon();
        Arc::new(pack)
    }

    /// A pack shipped with the renderer. It keeps the layout of the asset
    /// index's `minecraft/resourcepacks/*.zip`: `assets/<id>/` holds
    /// `pack.mcmeta`, `pack.png` and `assets/minecraft/...`, so unpacking the
    /// vanilla zips is all it takes to populate a built-in pack.
    pub fn builtin(assets_root: &Path, id: &str, name_key: &'static str) -> Arc<Self> {
        let root = assets_root.join(id);
        let pack = Self {
            id: id.to_owned(),
            title: id.to_owned(),
            description: String::new(),
            name_key: Some(name_key),
            description_key: None,
            icon: None,
            incompatible: false,
            builtin: true,
            source: Source::Directory {
                assets: root.join("assets/minecraft"),
                root,
            },
        };
        // The real packs ship `pack.mcmeta` (and its description) plus the
        // `pack.png` icon, exactly like a folder pack.
        finish(pack)
    }

    /// A pack stored as a folder containing `assets/minecraft`.
    pub fn directory(path: &Path) -> Result<Arc<Self>, String> {
        let id = file_name(path)?;
        let pack = Self {
            id: id.clone(),
            title: id,
            description: String::new(),
            name_key: None,
            description_key: None,
            icon: None,
            incompatible: false,
            builtin: false,
            source: Source::Directory {
                root: path.to_path_buf(),
                assets: path.join("assets/minecraft"),
            },
        };
        Ok(finish(pack))
    }

    /// A pack stored as a `.zip` with a vanilla resource pack layout.
    pub fn archive(path: &Path) -> Result<Arc<Self>, String> {
        let file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let archive =
            zip::ZipArchive::new(file).map_err(|err| format!("{}: {err}", path.display()))?;
        let id = file_name(path)?;
        let pack = Self {
            id: id.clone(),
            title: id,
            description: String::new(),
            name_key: None,
            description_key: None,
            icon: None,
            incompatible: false,
            builtin: false,
            source: Source::Zip {
                archive: Mutex::new(archive),
            },
        };
        Ok(finish(pack))
    }

    /// Bytes of a resource path such as
    /// `assets/minecraft/textures/gui/sprites/widget/button.png`.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        match &self.source {
            Source::Directory { assets, .. } => {
                let relative = path.strip_prefix(ROOT)?;
                std::fs::read(assets.join(relative)).ok()
            }
            Source::Zip { archive } => read_zip(archive, path),
        }
    }

    /// Bytes of a file at the pack root (`pack.mcmeta`, `pack.png`).
    fn read_root(&self, name: &str) -> Option<Vec<u8>> {
        match &self.source {
            Source::Directory { root, .. } => std::fs::read(root.join(name)).ok(),
            Source::Zip { archive } => read_zip(archive, name),
        }
    }

    fn load_meta(&mut self) {
        let Some(bytes) = self.read_root("pack.mcmeta") else {
            self.incompatible = true;
            self.description = String::new();
            return;
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            self.incompatible = true;
            return;
        };
        let Some(pack) = json.get("pack") else {
            self.incompatible = true;
            return;
        };
        if let Some(description) = pack.get("description").and_then(component_text) {
            self.description = description;
        }
        // `pack_format` is a hint, not a gate: a pack written for a nearby
        // version still applies here, and only a pack with no readable
        // metadata is reported as broken. 26.3's own packs declare a
        // `min_format`/`max_format` range (or `supported_formats`) and no
        // `pack_format` at all, so those count as metadata too.
        let format = pack.get("pack_format").and_then(|value| value.as_i64());
        let range = pack.get("min_format").is_some()
            || pack.get("max_format").is_some()
            || pack.get("supported_formats").is_some();
        self.incompatible = format.is_none() && !range;
    }

    fn load_icon(&mut self) {
        self.icon = self
            .read_root("pack.png")
            .and_then(|bytes| Texture::load_bytes(&bytes).ok())
            .map(Arc::new);
    }
}

fn finish(mut pack: Pack) -> Arc<Pack> {
    pack.load_meta();
    pack.load_icon();
    Arc::new(pack)
}

fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: not a valid pack name", path.display()))
}

fn read_zip(archive: &Mutex<zip::ZipArchive<File>>, name: &str) -> Option<Vec<u8>> {
    let mut archive = archive.lock().ok()?;
    let mut entry = archive.by_name(name).ok()?;
    if entry.is_dir() {
        return None;
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Text from a `pack.mcmeta` description, which may be a JSON text component.
fn component_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(strip_codes(text)),
        serde_json::Value::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                if let Some(text) = component_text(part) {
                    out.push_str(&text);
                }
            }
            Some(out)
        }
        serde_json::Value::Object(map) => {
            let mut out = map
                .get("text")
                .and_then(|text| text.as_str())
                .map(strip_codes)
                .unwrap_or_default();
            if let Some(extra) = map.get("extra").and_then(|extra| extra.as_array()) {
                for part in extra {
                    if let Some(text) = component_text(part) {
                        out.push_str(&text);
                    }
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Drop `§` formatting codes; the bitmap font draws the codes themselves.
fn strip_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '§' {
            chars.next();
        } else {
            out.push(ch);
        }
    }
    out
}

/// Id of the built-in `Default` pack. Vanilla keeps it in the selected list
/// too, and `options.txt` records its position in `resourcePacks`.
pub const VANILLA_ID: &str = "vanilla";

/// Installed packs plus the applied stack.
///
/// `available` is every pack found in the folder, sorted by id. `applied`
/// holds the ids of the applied packs, lowest priority first, so the last
/// entry is the pack that wins every texture lookup. It always holds
/// [`VANILLA_ID`] in its place in the stack: the default pack can be moved
/// up like any other row, which is how packs end up below it, but no other
/// pack may cross it.
pub struct Packs {
    pub dir: PathBuf,
    /// Built-in packs that always exist, applied or not.
    pub builtins: Vec<Arc<Pack>>,
    /// Every pack the player can apply: the built-ins plus the folder scan.
    pub available: Vec<Arc<Pack>>,
    pub applied: Vec<String>,
    pub vanilla: Arc<Pack>,
}

impl Packs {
    /// `assets_root` is the directory that holds `minecraft/` and the built-in
    /// pack folders; the built-ins read `assets_root/<id>/minecraft`.
    pub fn new(vanilla: Arc<Pack>, dir: PathBuf, assets_root: &Path) -> Self {
        let builtins = BUILTIN_PACKS
            .iter()
            .map(|(id, name)| Pack::builtin(assets_root, id, name))
            .collect();
        Self {
            dir,
            builtins,
            available: Vec::new(),
            applied: Vec::new(),
            vanilla,
        }
    }

    /// Find the folder and archive packs. Directory scans are only run when
    /// the screen opens or a drop lands, never per frame.
    pub fn scan(&mut self) {
        self.available = self.builtins.clone();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            self.applied
                .retain(|id| self.available.iter().any(|pack| &pack.id == id));
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let pack = if path.is_dir() {
                if !path.join("pack.mcmeta").is_file() {
                    continue;
                }
                Pack::directory(&path)
            } else if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            {
                Pack::archive(&path)
            } else {
                continue;
            };
            match pack {
                Ok(pack) => self.available.push(pack),
                Err(err) => eprintln!("[packs] {err}"),
            }
        }
        self.available.sort_by(|a, b| a.id.cmp(&b.id));
        // An applied pack that was deleted from the folder disappears from the
        // stack instead of silently keeping its textures.
        self.applied.retain(|id| {
            id == VANILLA_ID || self.available.iter().any(|pack| &pack.id == id)
        });
    }

    pub fn pack(&self, id: &str) -> Option<&Arc<Pack>> {
        self.available.iter().find(|pack| pack.id == id)
    }

    /// Ids of the packs installed in the folder, lowest priority first as
    /// `scan` lists them. The built-in packs are left out: they are offered
    /// in the list, not installed by the player, so applying them has to stay
    /// a choice.
    pub fn installed_ids(&self) -> Vec<String> {
        self.available
            .iter()
            .filter(|pack| !self.builtins.iter().any(|builtin| builtin.id == pack.id))
            .map(|pack| pack.id.clone())
            .collect()
    }

    pub fn is_applied(&self, id: &str) -> bool {
        self.applied.iter().any(|applied| applied == id)
    }

    /// Move a pack to the top of the applied stack, like clicking it in the
    /// "Available" list.
    pub fn enable(&mut self, id: &str) {
        if self.is_applied(id) || (id != VANILLA_ID && self.pack(id).is_none()) {
            return;
        }
        if !self.is_applied(VANILLA_ID) {
            self.applied.insert(0, VANILLA_ID.to_owned());
        }
        self.applied.push(id.to_owned());
    }

    pub fn disable(&mut self, id: &str) {
        // The default pack is required and stays applied.
        if id == VANILLA_ID {
            return;
        }
        self.applied.retain(|applied| applied != id);
    }

    /// Whether the pack can move toward the end of the stack (down its list).
    /// The default pack is reorderable like any other; only turning it off is
    /// impossible.
    pub fn can_shift_down(&self, id: &str) -> bool {
        self.applied
            .iter()
            .position(|applied| applied == id)
            .is_some_and(|index| index > 0)
    }

    /// Whether the pack can move toward the start of the stack (up its list).
    pub fn can_shift_up(&self, id: &str) -> bool {
        self.applied
            .iter()
            .position(|applied| applied == id)
            .is_some_and(|index| index + 1 < self.applied.len())
    }

    /// Whether the pack can be turned off: every applied pack except the
    /// required default one.
    pub fn can_disable(&self, id: &str) -> bool {
        id != VANILLA_ID
    }

    /// Move an applied pack one slot toward the top of the stack (higher
    /// priority) or the bottom. Every applied pack moves, the default one
    /// included: its art loses to the packs above it and wins over the packs
    /// below it, exactly like vanilla's single ordered list.
    pub fn shift(&mut self, id: &str, up: bool) {
        let Some(index) = self.applied.iter().position(|applied| applied == id) else {
            return;
        };
        let target = if up {
            index + 1
        } else if index == 0 {
            return;
        } else {
            index - 1
        };
        if target >= self.applied.len() {
            return;
        }
        self.applied.swap(index, target);
    }

    /// The pack stack handed to the texture manager, lowest priority first.
    /// The default pack keeps its place in the stack, so moving it up lets its
    /// art win over the packs below it, exactly like the game's one ordered
    /// list.
    pub fn stack(&self) -> Vec<Arc<Pack>> {
        let mut stack = Vec::with_capacity(self.applied.len() + 1);
        for id in &self.applied {
            if id == VANILLA_ID {
                stack.push(Arc::clone(&self.vanilla));
            } else if let Some(pack) = self.pack(id) {
                stack.push(Arc::clone(pack));
            }
        }
        if stack.is_empty() {
            stack.push(Arc::clone(&self.vanilla));
        }
        stack
    }
}

/// Copy a dropped pack into the packs folder without overwriting anything the
/// player already has. Returns the new pack id.
pub fn install(dir: &Path, source: &Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let name = file_name(source)?;
    let target = unique_path(dir, &name);
    if source.is_dir() {
        copy_directory(source, &target)?;
    } else {
        std::fs::copy(source, &target)
            .map_err(|err| format!("{}: {err}", target.display()))?;
    }
    file_name(&target)
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let extension = path.extension().and_then(|ext| ext.to_str());
    for index in 2..1000 {
        let file = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        candidate = dir.join(file);
        if !candidate.exists() {
            return candidate;
        }
    }
    candidate
}

fn copy_directory(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::create_dir_all(target).map_err(|err| format!("{}: {err}", target.display()))?;
    let entries = std::fs::read_dir(source).map_err(|err| format!("{}: {err}", source.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = target.join(entry.file_name());
        if from.is_dir() {
            copy_directory(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|err| format!("{}: {err}", to.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{component_text, install, unique_path, Pack, Packs, VANILLA_ID};
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("mcrender-pack-test").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn description_accepts_strings_and_components() {
        let plain: serde_json::Value = serde_json::from_str("\"Simple\"").unwrap();
        assert_eq!(component_text(&plain).unwrap(), "Simple");
        let component: serde_json::Value =
            serde_json::from_str("{\"text\":\"Hi \",\"extra\":[\"there\"]}").unwrap();
        assert_eq!(component_text(&component).unwrap(), "Hi there");
        let codes: serde_json::Value = serde_json::from_str("\"§7Grey\"").unwrap();
        assert_eq!(component_text(&codes).unwrap(), "Grey");
    }

    #[test]
    fn unique_names_never_overwrite() {
        let dir = temp_dir("unique");
        std::fs::write(dir.join("Pack.zip"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "Pack.zip"), dir.join("Pack (2).zip"));
    }

    #[test]
    fn dropped_zip_is_installed_and_scanned() {
        let dir = temp_dir("install");
        let packs = dir.join("resourcepacks");
        let source = dir.join("Fresh.zip");
        let mut file = zip::ZipWriter::new(std::fs::File::create(&source).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        file.start_file("pack.mcmeta", options).unwrap();
        file.write_all(br#"{"pack":{"pack_format":15,"description":"Fresh"}}"#)
            .unwrap();
        file.start_file("assets/minecraft/textures/gui/sprites/widget/button.png", options)
            .unwrap();
        file.write_all(b"not a real png").unwrap();
        file.finish().unwrap();

        let id = install(&packs, &source).unwrap();
        assert_eq!(id, "Fresh.zip");

        let mut list = Packs::new(Pack::vanilla(&dir), packs.clone(), &dir.join("assets"));
        list.scan();
        // The two built-in packs are always listed next to the scanned ones.
        assert_eq!(list.available.len(), 3);
        {
            let pack = list
                .available
                .iter()
                .find(|pack| pack.id == "Fresh.zip")
                .expect("dropped pack is listed");
            assert_eq!(pack.title, "Fresh.zip");
            assert_eq!(pack.description, "Fresh");
            assert!(!pack.incompatible);
            assert!(pack
                .read("assets/minecraft/textures/gui/sprites/widget/button.png")
                .is_some_and(|bytes| bytes == b"not a real png"));
            assert!(pack
                .read("assets/minecraft/textures/gui/missing.png")
                .is_none());
        }
        let id = "Fresh.zip".to_owned();
        list.enable(&id);
        assert_eq!(list.stack().len(), 2);
        // A built-in pack sits in the same list and can be applied too.
        assert!(list.pack("high_contrast").is_some());
        list.enable("high_contrast");
        assert_eq!(list.stack().len(), 3);
    }

    #[test]
    fn installed_ids_skip_the_builtins() {
        let dir = temp_dir("installed_ids");
        let packs = dir.join("resourcepacks");
        let source = dir.join("Fresh.zip");
        let mut file = zip::ZipWriter::new(std::fs::File::create(&source).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        file.start_file("pack.mcmeta", options).unwrap();
        file.write_all(br#"{"pack":{"pack_format":15,"description":"Fresh"}}"#)
            .unwrap();
        file.finish().unwrap();
        install(&packs, &source).unwrap();

        let mut list = Packs::new(Pack::vanilla(&dir), packs, &dir.join("assets"));
        list.scan();
        assert_eq!(list.installed_ids(), vec!["Fresh.zip".to_owned()]);
        // With nothing in the folder, only the built-ins are listed.
        let empty = temp_dir("installed_ids_empty");
        let mut list = Packs::new(
            Pack::vanilla(&empty),
            empty.join("resourcepacks"),
            &empty.join("assets"),
        );
        list.scan();
        assert!(list.installed_ids().is_empty());
    }

    #[test]
    fn priority_moves_with_the_stack() {
        let dir = temp_dir("priority");
        let mut list = Packs::new(
            Pack::vanilla(&dir),
            dir.join("resourcepacks"),
            &dir.join("assets"),
        );
        list.applied = vec![
            VANILLA_ID.to_owned(),
            "a".to_owned(),
            "b".to_owned(),
        ];
        list.shift("a", true);
        assert_eq!(
            list.applied,
            vec![VANILLA_ID.to_owned(), "b".to_owned(), "a".to_owned()]
        );
        list.shift("a", false);
        assert_eq!(
            list.applied,
            vec![VANILLA_ID.to_owned(), "a".to_owned(), "b".to_owned()]
        );
        // The default pack reorders like any other: it may lose priority to the
        // packs it sits below and win over the ones it sits above. Only turning
        // it off is impossible.
        assert!(list.can_shift_up(VANILLA_ID));
        assert!(!list.can_shift_down(VANILLA_ID));
        list.shift(VANILLA_ID, true);
        assert_eq!(
            list.applied,
            vec!["a".to_owned(), VANILLA_ID.to_owned(), "b".to_owned()]
        );
        assert!(list.can_shift_down(VANILLA_ID));
        list.shift(VANILLA_ID, false);
        assert_eq!(
            list.applied,
            vec![VANILLA_ID.to_owned(), "a".to_owned(), "b".to_owned()]
        );
        assert!(!list.can_shift_up("b"));
        assert!(!list.can_shift_down(VANILLA_ID));
        list.disable("b");
        assert_eq!(
            list.applied,
            vec![VANILLA_ID.to_owned(), "a".to_owned()]
        );
        list.disable(VANILLA_ID);
        assert!(list.is_applied(VANILLA_ID));
    }
}
