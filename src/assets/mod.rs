//! Textures, resource packs and the vanilla asset set used by the menu screens.
//!
//! No texture is referenced by a fixed path any more: everything goes through
//! [`TextureManager`], which resolves a resource path against the applied pack
//! stack (built-in pack first, then each applied pack from lowest to highest
//! priority). The named fields on [`Assets`] are just the resolved handles of
//! the built-in game's GUI art, refreshed by [`Assets::reload_textures`] when
//! the stack changes.

pub mod download;
pub mod font;
pub mod lang;
pub mod pack;
pub mod texture;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::audio::SoundEvents;
use crate::assets::font::Font;
use crate::assets::lang::LanguageManager;
use crate::assets::pack::{Pack, Packs};
use crate::assets::texture::TextureManager;
use crate::gfx::{PanoramaFaces, software};

/// Identity handed to every new [`Texture`]. A resource reload drops the old
/// textures and allocates new ones, and the allocator is free to reuse their
/// addresses, so GPU upload caches key on this counter rather than on the
/// `Arc` pointer: a pointer-keyed cache would hand a fresh texture the stale
/// upload of whatever lived at that address before, which showed up as every
/// GUI texture turning into the wrong image after a few pack moves.
static NEXT_TEXTURE_ID: AtomicU64 = AtomicU64::new(1);


fn next_texture_id() -> u64 {
    NEXT_TEXTURE_ID.fetch_add(1, Ordering::Relaxed)
}

/// An 8-bit RGBA image stored as `0xAARRGGBB` words (row major, top row first).
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u32>,
    /// Bumped whenever `data` changes, so GPU backends know to re-upload the
    /// texture even though the cache key is stable.
    pub generation: u32,
    /// Unique for the lifetime of the process; see [`NEXT_TEXTURE_ID`].
    pub id: u64,
}

impl Texture {
    pub fn new(width: u32, height: u32, data: Vec<u32>) -> Self {
        Self {
            width,
            height,
            data,
            generation: 0,
            id: next_texture_id(),
        }
    }

    /// Decode a PNG/JPEG byte slice. The expensive part is `to_rgba8`, so the
    /// callers batch their decodes across threads.
    pub fn load_bytes(bytes: &[u8]) -> Result<Self, String> {
        let image = image::load_from_memory(bytes).map_err(|err| err.to_string())?;
        let rgba = image.to_rgba8();
        let (width, height) = rgba.dimensions();
        let data = rgba
            .pixels()
            .map(|p| {
                let [r, g, b, a] = p.0;
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
            })
            .collect();
        Ok(Self::new(width, height, data))
    }

    #[inline]
    pub fn texel(&self, x: i32, y: i32) -> (f32, f32, f32, f32) {
        let x = x.clamp(0, self.width as i32 - 1) as u32;
        let y = y.clamp(0, self.height as i32 - 1) as u32;
        let c = self.data[(y * self.width + x) as usize];
        (
            ((c >> 16) & 0xFF) as f32,
            ((c >> 8) & 0xFF) as f32,
            (c & 0xFF) as f32,
            ((c >> 24) & 0xFF) as f32,
        )
    }

    /// Bilinear sample at a texel-space position (texel centers are at +0.5).
    #[inline]
    pub fn bilinear_texel(&self, x: f32, y: f32) -> (f32, f32, f32, f32) {
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (x0, y0) = (x0 as i32, y0 as i32);
        let (r00, g00, b00, a00) = self.texel(x0, y0);
        let (r10, g10, b10, a10) = self.texel(x0 + 1, y0);
        let (r01, g01, b01, a01) = self.texel(x0, y0 + 1);
        let (r11, g11, b11, a11) = self.texel(x0 + 1, y0 + 1);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        (
            lerp(lerp(r00, r10, fx), lerp(r01, r11, fx), fy),
            lerp(lerp(g00, g10, fx), lerp(g01, g11, fx), fy),
            lerp(lerp(b00, b10, fx), lerp(b01, b11, fx), fy),
            lerp(lerp(a00, a10, fx), lerp(a01, a11, fx), fy),
        )
    }

    /// Bilinear sample that wraps on both axes, matching the REPEAT texture
    /// addressing the GPU backends use for tiled backgrounds.
    #[inline]
    pub fn bilinear_texel_repeat(&self, x: f32, y: f32) -> (f32, f32, f32, f32) {
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let width = self.width as i32;
        let height = self.height as i32;
        let wrap_x = |value: i32| value.rem_euclid(width);
        let wrap_y = |value: i32| value.rem_euclid(height);
        let (x0, y0) = (wrap_x(x0 as i32), wrap_y(y0 as i32));
        let (x1, y1) = (wrap_x(x0 + 1), wrap_y(y0 + 1));
        let (r00, g00, b00, a00) = self.texel(x0, y0);
        let (r10, g10, b10, a10) = self.texel(x1, y0);
        let (r01, g01, b01, a01) = self.texel(x0, y1);
        let (r11, g11, b11, a11) = self.texel(x1, y1);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        (
            lerp(lerp(r00, r10, fx), lerp(r01, r11, fx), fy),
            lerp(lerp(g00, g10, fx), lerp(g01, g11, fx), fy),
            lerp(lerp(b00, b10, fx), lerp(b01, b11, fx), fy),
            lerp(lerp(a00, a10, fx), lerp(a01, a11, fx), fy),
        )
    }

    /// Bilinear sample with normalised coordinates (`v` measured from the top).
    #[inline]
    pub fn sample_uv(&self, u: f32, v: f32) -> [f32; 3] {
        let (r, g, b, _) =
            self.bilinear_texel(u * self.width as f32 - 0.5, v * self.height as f32 - 0.5);
        [r, g, b]
    }

    /// Bilinear sample that wraps in `u`. A cube boundary can produce `u = 0`
    /// on one face and `u = 1` on its neighbour; clamping would sample two
    /// different edge columns and leave a visible seam.
    #[inline]
    pub fn sample_uv_wrapped(&self, u: f32, v: f32) -> [f32; 3] {
        let x = u * self.width as f32 - 0.5;
        let y = v * self.height as f32 - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let width = self.width as i32;
        let wrap = |x: i32| x.rem_euclid(width);
        let (r00, g00, b00, _) = self.texel(wrap(x0 as i32), y0 as i32);
        let (r10, g10, b10, _) = self.texel(wrap(x0 as i32 + 1), y0 as i32);
        let (r01, g01, b01, _) = self.texel(wrap(x0 as i32), y0 as i32 + 1);
        let (r11, g11, b11, _) = self.texel(wrap(x0 as i32 + 1), y0 as i32 + 1);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        [
            lerp(lerp(r00, r10, fx), lerp(r01, r11, fx), fy),
            lerp(lerp(g00, g10, fx), lerp(g01, g11, fx), fy),
            lerp(lerp(b00, b10, fx), lerp(b01, b11, fx), fy),
        ]
    }

    /// Rows as tightly packed RGBA bytes, for GPU upload.
    pub fn rgba_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * 4);
        for &c in &self.data {
            out.extend_from_slice(&[
                ((c >> 16) & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                (c & 0xFF) as u8,
                ((c >> 24) & 0xFF) as u8,
            ]);
        }
        out
    }
}

/// A title panorama set found on disk. Only sets that are actually shown are
/// decoded; each one is six 1024 px faces, ~24 MB of pixels.
pub struct PanoramaSet {
    pub name: String,
}

/// Pack paths that make up the GUI chrome. Preloaded together so the first
/// frame after a pack change does not decode one texture at a time.
const GUI_TEXTURES: [&str; 11] = [
    "textures/gui/widgets.png",
    "textures/gui/slider.png",
    "textures/gui/accessibility.png",
    "textures/gui/header_separator.png",
    "textures/gui/footer_separator.png",
    "textures/gui/title/minecraft.png",
    "textures/gui/title/edition.png",
    "textures/gui/resource_packs.png",
    "textures/misc/unknown_pack.png",
    "textures/gui/menu_background.png",
    "textures/gui/menu_list_background.png",
];

/// Folder name of the default (unversioned) panorama set.
pub const DEFAULT_PANORAMA_SET: &str = "1.20.1";

/// A pack's tiled menu backdrop.
pub struct Backdrop {
    pub texture: Arc<Texture>,
    /// True for `options_background.png`, which vanilla 1.20.1 draws at 25 %
    /// brightness (`Screen.renderDirtBackground`). `menu_background.png` is
    /// blitted as-is, because 1.20.5+ packs already ship it darkened.
    pub dim: bool,
}

pub struct Assets {
    /// Dynamic lookup used for every texture the renderer draws.
    pub textures: Arc<TextureManager>,
    /// Installed resource packs and the applied stack.
    pub packs: Packs,
    /// Project root containing `assets/`.
    pub root: PathBuf,
    pub widgets: Arc<Texture>,
    /// Vanilla `gui/slider.png`: dark track and light handle sprites.
    pub slider: Arc<Texture>,
    pub accessibility: Arc<Texture>,
    /// 1.21 submenu chrome: the list section's wash and its 2 px separators.
    pub header_separator: Arc<Texture>,
    pub footer_separator: Arc<Texture>,
    pub menu_background: Arc<Texture>,
    pub menu_list_background: Arc<Texture>,
    pub logo: Arc<Texture>,
    pub edition: Arc<Texture>,
    /// `gui/resource_packs.png`: the pack-selection arrow sprites.
    pub resource_packs: Arc<Texture>,
    /// `misc/unknown_pack.png`: icon for packs without `pack.png`.
    pub unknown_pack: Arc<Texture>,
    /// The menu backdrop of a pack that brings UI art of its own: those packs
    /// want a tiled background instead of the panorama (Programmer Art keeps
    /// the dirt, High Contrast overrides it with black). Panorama-only packs
    /// leave this `None`.
    pub backdrop: Option<Backdrop>,
    pub white: Arc<Texture>,
    /// Title panorama set names from the installed client versions, 1.20.1
    /// first. The faces are decoded on first use and cached in
    /// `panorama_cache`.
    pub panorama_sets: Vec<PanoramaSet>,
    /// Decoded faces, keyed by set name. Only a stack that overrides the
    /// panorama faces clears this, so toggling a UI-only pack does not force a
    /// ~24 MB re-decode plus a blur rebuild.
    panorama_cache: Mutex<HashMap<String, Arc<PanoramaFaces>>>,
    /// Ids of the packs that provide the title panorama, lowest priority first.
    /// Faces are only re-decoded when this changes, so toggling an unrelated
    /// pack does not throw away (and rebuild) the cubemap and its blur chain.
    panorama_provider: String,
    /// Bumped by every reload. The frame loop compares it to notice that its
    /// cached faces are stale without comparing texture identities.
    pub generation: u64,
    pub font: Font,
    pub splashes: Vec<String>,
    pub lang: LanguageManager,
    /// `sounds.json` from the applied stack: the sound engine plays events
    /// by name and never hard-codes a file.
    pub sounds: SoundEvents,
}

/// Everything that has to be re-resolved when the pack stack changes.
struct Resolved {
    widgets: Arc<Texture>,
    slider: Arc<Texture>,
    accessibility: Arc<Texture>,
    header_separator: Arc<Texture>,
    footer_separator: Arc<Texture>,
    menu_background: Arc<Texture>,
    menu_list_background: Arc<Texture>,
    logo: Arc<Texture>,
    edition: Arc<Texture>,
    resource_packs: Arc<Texture>,
    unknown_pack: Arc<Texture>,
    backdrop: Option<Backdrop>,
    panorama_sets: Vec<PanoramaSet>,
    font: Font,
}

impl Assets {
    pub fn load(root: &Path) -> Result<Self, String> {
        let vanilla = Pack::vanilla(&root.join("assets/minecraft"));
        let textures = Arc::new(TextureManager::new(Arc::clone(&vanilla)));
        let mut packs = Packs::new(vanilla, root.join("resourcepacks"), &root.join("assets"));
        packs.scan();

        let splashes_path = root.join("assets/minecraft/texts/splashes.txt");
        let splashes = std::fs::read_to_string(&splashes_path)
            .map_err(|_| {
                format!(
                    "missing asset texts/splashes.txt\n\
                     the first launch downloads them from Mojang; use the MCRender page to retry"
                )
            })?
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();

        let sounds = load_sounds(&textures);

        // The language files are large and independent of the textures, so
        // they load alongside the parallel texture decode.
        let (resolved, lang) = std::thread::scope(|scope| -> Result<(Resolved, LanguageManager), String> {
            let lang = scope.spawn(|| LanguageManager::load(root));
            let resolved = resolve(&textures, root)?;
            Ok((resolved, lang.join().expect("language loader panicked")?))
        })?;

        Ok(Self {
            textures,
            packs,
            root: root.to_path_buf(),
            widgets: resolved.widgets,
            slider: resolved.slider,
            accessibility: resolved.accessibility,
            header_separator: resolved.header_separator,
            footer_separator: resolved.footer_separator,
            menu_background: resolved.menu_background,
            menu_list_background: resolved.menu_list_background,
            logo: resolved.logo,
            edition: resolved.edition,
            resource_packs: resolved.resource_packs,
            unknown_pack: resolved.unknown_pack,
            backdrop: resolved.backdrop,
            white: Arc::new(software::white_texture()),
            panorama_sets: resolved.panorama_sets,
            panorama_cache: Mutex::new(HashMap::new()),
            panorama_provider: String::new(),
            generation: 0,
            font: resolved.font,
            splashes,
            lang,
            sounds,
        })
    }

    /// Re-resolve every held texture through the current pack stack. Fonts and
    /// panoramas are included, because a pack may override them too.
    pub fn reload_textures(&mut self) -> Result<(), String> {
        let resolved = resolve(&self.textures, &self.root)?;
        self.widgets = resolved.widgets;
        self.slider = resolved.slider;
        self.accessibility = resolved.accessibility;
        self.header_separator = resolved.header_separator;
        self.footer_separator = resolved.footer_separator;
        self.menu_background = resolved.menu_background;
        self.menu_list_background = resolved.menu_list_background;
        self.logo = resolved.logo;
        self.edition = resolved.edition;
        self.resource_packs = resolved.resource_packs;
        self.unknown_pack = resolved.unknown_pack;
        self.backdrop = resolved.backdrop;
        self.panorama_sets = resolved.panorama_sets;
        // Faces only need re-decoding when the packs that *provide* them
        // changed. Toggling a pack that does not ship a panorama (any UI pack,
        // even with a panorama pack already applied) must leave the cubemap and
        // its blur chain alone.
        let provider = self.panorama_provider_key();
        if provider != self.panorama_provider {
            self.panorama_cache
                .lock()
                .expect("panorama cache lock")
                .clear();
            self.panorama_provider = provider;
        }
        self.generation = self.generation.wrapping_add(1);
        self.font = resolved.font;
        // A pack may override `sounds.json`, so the registry follows the
        // textures through the same reload.
        self.sounds = load_sounds(&self.textures);
        Ok(())
    }

    /// Bytes of `sounds/<name>.ogg`, resolved through the applied stack so a
    /// pack can replace any sound the menu plays.
    pub fn sound_bytes(&self, name: &str) -> Option<Arc<[u8]>> {
        let bytes = self.textures.bytes(&format!("sounds/{name}.ogg"))?;
        Some(Arc::from(bytes))
    }

    /// Rescan the packs folder and rebuild the stack from `applied`.
    pub fn apply_packs(&mut self) -> Result<(), String> {
        self.textures.set_packs(self.packs.stack());
        self.reload_textures()
    }

    /// Replace the applied stack (ids lowest priority first) and re-resolve
    /// every texture. Ids of packs that are no longer installed are dropped.
    /// The default pack is required, so it is inserted at the bottom of the
    /// stack when the saved list leaves it out.
    pub fn set_applied_packs(&mut self, ids: Vec<String>) -> Result<(), String> {
        let mut installed: Vec<String> = Vec::with_capacity(ids.len());
        for id in ids {
            if id == crate::assets::pack::VANILLA_ID {
                // A duplicated `vanilla` entry in a hand-edited options.txt
                // would otherwise list the default pack twice.
                if installed.iter().any(|kept| kept == &id) {
                    continue;
                }
            } else if self.packs.pack(&id).is_none() {
                continue;
            }
            installed.push(id);
        }
        if !installed
            .iter()
            .any(|id| id == crate::assets::pack::VANILLA_ID)
        {
            installed.insert(0, crate::assets::pack::VANILLA_ID.to_owned());
        }
        self.packs.applied = installed;
        self.apply_packs()
    }

    /// Re-read the packs folder (a pack was dropped or deleted). Textures are
    /// only re-decoded when the applied stack actually changed.
    pub fn rescan_packs(&mut self) -> Result<(), String> {
        let before = self.packs.applied.clone();
        self.packs.scan();
        if self.packs.applied == before {
            return Ok(());
        }
        self.apply_packs()
    }

    pub fn text(&self, key: &str) -> String {
        self.lang.text(key)
    }

    pub fn text_args(&self, key: &str, args: &[&str]) -> String {
        self.lang.format(key, args)
    }

    /// Pack name: built-in packs are translated, stored packs show their file
    /// name, exactly like vanilla's `Pack.getName()`.
    pub fn pack_name<'a>(&'a self, pack: &'a Pack) -> Cow<'a, str> {
        match pack.name_key {
            Some(key) => Cow::Owned(self.text(key)),
            None => Cow::Borrowed(&pack.title),
        }
    }

    pub fn pack_description<'a>(&'a self, pack: &'a Pack) -> Cow<'a, str> {
        match pack.description_key {
            Some(key) => Cow::Owned(self.text(key)),
            None => Cow::Borrowed(&pack.description),
        }
    }

    /// Pack ids that supply the title panorama faces, lowest priority first.
    fn panorama_provider_key(&self) -> String {
        self.packs
            .stack()
            .iter()
            .filter(|pack| {
                pack.read("assets/minecraft/textures/gui/title/background/panorama_0.png")
                    .is_some()
            })
            .map(|pack| pack.id.clone())
            .collect::<Vec<_>>()
            .join("|")
    }

    /// Panorama set by version name, falling back to the default set. The
    /// faces are decoded on first use and kept until the next reload: only the
    /// set being drawn costs memory, instead of every installed version's.
    pub fn panorama_set(&self, name: &str) -> Arc<PanoramaFaces> {
        let default = self
            .panorama_sets
            .first()
            .map(|set| set.name.clone())
            .expect("at least the default panorama set is listed");
        let name = self
            .panorama_sets
            .iter()
            .find(|set| set.name == name)
            .map(|set| set.name.clone())
            .unwrap_or_else(|| default.clone());
        if let Some(faces) = self
            .panorama_cache
            .lock()
            .expect("panorama cache lock")
            .get(&name)
            .cloned()
        {
            return faces;
        }
        let faces = match load_faces(&self.textures, &name) {
            Ok(faces) => faces,
            Err(err) => {
                eprintln!("[panorama] {err}");
                // A broken override or a missing set must not take the menu
                // background away: fall back to the default set.
                if name != default {
                    load_faces(&self.textures, &default).expect("default panorama faces")
                } else {
                    panic!("default panorama faces: {err}")
                }
            }
        };
        self.panorama_cache
            .lock()
            .expect("panorama cache lock")
            .insert(name, faces.clone());
        faces
    }
}

/// Parse `sounds.json` through the applied stack. A tree without it (or with
/// a corrupt one) still starts: the sound engine then plays nothing and says
/// which event it could not resolve.
fn load_sounds(textures: &TextureManager) -> SoundEvents {
    match textures.bytes("sounds.json") {
        Some(bytes) => SoundEvents::parse(&bytes),
        None => {
            eprintln!("[sound] sounds.json is missing; the menu will be silent");
            SoundEvents::default()
        }
    }
}

fn resolve(textures: &Arc<TextureManager>, root: &Path) -> Result<Resolved, String> {
    textures.preload(&GUI_TEXTURES);
    // A pack that replaces the widget sheet (or the options background itself)
    // is a UI pack: vanilla draws those screens over the tiled
    // `options_background.png` rather than the panorama. Programmer Art brings
    // the old widgets and therefore keeps the dirt; High Contrast ships a black
    // `options_background.png`. A panorama-only pack leaves the panorama alone.
    let backdrop = if textures.has_override("textures/gui/menu_background.png") {
        // 1.20.5+ packs replace the screen background outright, and vanilla
        // blits `menu_background.png` as-is. High Contrast ships an opaque
        // black one, which is what makes its menus pure black; Programmer
        // Art's is already the darkened dirt, so dimming it again would be
        // far darker than the game.
        textures
            .texture("textures/gui/menu_background.png")
            .map(|texture| Backdrop { texture, dim: false })
    } else if textures.has_override("textures/gui/widgets.png")
        || textures.has_override("textures/gui/options_background.png")
    {
        // The 1.20.1 path: `Screen.renderDirtBackground` multiplies
        // `options_background.png` by 0.25.
        textures
            .texture("textures/gui/options_background.png")
            .map(|texture| Backdrop { texture, dim: true })
    } else {
        None
    };
    let panorama_sets = find_panorama_sets(root);
    Ok(Resolved {
        widgets: textures.texture_required(GUI_TEXTURES[0])?,
        slider: textures.texture_required(GUI_TEXTURES[1])?,
        accessibility: textures.texture_required(GUI_TEXTURES[2])?,
        header_separator: textures.texture_required(GUI_TEXTURES[3])?,
        footer_separator: textures.texture_required(GUI_TEXTURES[4])?,
        menu_background: textures.texture_required(GUI_TEXTURES[9])?,
        menu_list_background: textures.texture_required(GUI_TEXTURES[10])?,
        logo: textures.texture_required(GUI_TEXTURES[5])?,
        edition: textures.texture_required(GUI_TEXTURES[6])?,
        resource_packs: textures.texture_required(GUI_TEXTURES[7])?,
        unknown_pack: textures.texture_required(GUI_TEXTURES[8])?,
        backdrop,
        panorama_sets,
        font: Font::load(textures)?,
    })
}

/// Panorama set names come from the built-in pack's folder layout; the faces
/// themselves are resolved through the manager when the set is first drawn, so
/// a pack can override any of them.
fn find_panorama_sets(root: &Path) -> Vec<PanoramaSet> {
    let background = root.join("assets/minecraft/textures/gui/title/background");
    let mut set_names = vec![DEFAULT_PANORAMA_SET.to_owned()];
    if let Ok(entries) = std::fs::read_dir(&background) {
        let mut extra = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                extra.push(name.to_owned());
            }
        }
        extra.sort();
        set_names.extend(extra);
    }

    set_names
        .into_iter()
        .map(|name| PanoramaSet { name })
        .collect()
}

fn load_faces(textures: &TextureManager, set: &str) -> Result<Arc<PanoramaFaces>, String> {
    let prefix = if set == DEFAULT_PANORAMA_SET {
        "textures/gui/title/background".to_owned()
    } else {
        format!("textures/gui/title/background/{set}")
    };
    let mut faces: [Option<Arc<Texture>>; 6] = Default::default();
    std::thread::scope(|scope| -> Result<(), String> {
        let handles: Vec<_> = (0..6)
            .map(|face| {
                let path = format!("{prefix}/panorama_{face}.png");
                scope.spawn(move || textures.texture_required(&path))
            })
            .collect();
        for (slot, handle) in faces.iter_mut().zip(handles) {
            *slot = Some(handle.join().expect("panorama face loader panicked")?);
        }
        Ok(())
    })?;
    Ok(Arc::new(PanoramaFaces {
        half_blur: None,
        faces: faces.map(|face| face.expect("every panorama face is loaded")),
    }))
}
