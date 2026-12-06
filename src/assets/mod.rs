//! Textures, resource packs and the vanilla asset set used by the menu screens.
//!
//! No texture is referenced by a fixed path any more: everything goes through
//! [`TextureManager`], which resolves a resource path against the applied pack
//! stack (built-in pack first, then each applied pack from lowest to highest
//! priority). The named fields on [`Assets`] are just the resolved handles of
//! the built-in game's GUI art, refreshed by [`Assets::reload_textures`] when
//! the stack changes.

pub mod arabic;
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
    ///
    /// The cube sampler is the hottest loop in the software backdrop, so this
    /// skips the alpha channel and the per-texel tuple plumbing of
    /// [`Texture::bilinear_texel`]. The arithmetic and the clamping are the
    /// same, so the result is unchanged.
    #[inline]
    pub fn sample_uv(&self, u: f32, v: f32) -> [f32; 3] {
        let x = u * self.width as f32 - 0.5;
        let y = v * self.height as f32 - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let last_x = self.width as i32 - 1;
        let last_y = self.height as i32 - 1;
        let xi = (x0 as i32).clamp(0, last_x) as usize;
        let xj = (x0 as i32 + 1).clamp(0, last_x) as usize;
        let yi = (y0 as i32).clamp(0, last_y) as usize;
        let yj = (y0 as i32 + 1).clamp(0, last_y) as usize;
        let stride = self.width as usize;
        let data = &self.data;
        let c00 = data[yi * stride + xi];
        let c10 = data[yi * stride + xj];
        let c01 = data[yj * stride + xi];
        let c11 = data[yj * stride + xj];
        let mix = |shift: u32| {
            let p00 = ((c00 >> shift) & 0xFF) as f32;
            let p10 = ((c10 >> shift) & 0xFF) as f32;
            let p01 = ((c01 >> shift) & 0xFF) as f32;
            let p11 = ((c11 >> shift) & 0xFF) as f32;
            let top = p00 + (p10 - p00) * fx;
            let bottom = p01 + (p11 - p01) * fx;
            top + (bottom - top) * fy
        };
        [mix(16), mix(8), mix(0)]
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
const GUI_TEXTURES: [&str; 39] = [
    "textures/gui/sprites/widget/button.png",
    "textures/gui/sprites/widget/button_highlighted.png",
    "textures/gui/sprites/widget/button_disabled.png",
    "textures/gui/sprites/widget/slider.png",
    "textures/gui/sprites/widget/slider_handle.png",
    "textures/gui/sprites/widget/slider_handle_highlighted.png",
    "textures/gui/sprites/transferable_list/select.png",
    "textures/gui/sprites/transferable_list/select_highlighted.png",
    "textures/gui/sprites/transferable_list/unselect.png",
    "textures/gui/sprites/transferable_list/unselect_highlighted.png",
    "textures/gui/sprites/transferable_list/move_up.png",
    "textures/gui/sprites/transferable_list/move_up_highlighted.png",
    "textures/gui/sprites/transferable_list/move_down.png",
    "textures/gui/sprites/transferable_list/move_down_highlighted.png",
    "textures/gui/header_separator.png",
    "textures/gui/footer_separator.png",
    "textures/gui/title/minecraft.png",
    "textures/gui/title/edition.png",
    "textures/misc/unknown_pack.png",
    "textures/gui/menu_background.png",
    "textures/gui/menu_list_background.png",
    "textures/gui/sprites/widget/tab.png",
    "textures/gui/sprites/widget/tab_selected.png",
    "textures/gui/sprites/widget/tab_highlighted.png",
    "textures/gui/sprites/widget/tab_selected_highlighted.png",
    "textures/gui/sprites/widget/text_field.png",
    "textures/gui/sprites/widget/text_field_highlighted.png",
    "textures/gui/sprites/widget/scroller.png",
    "textures/gui/sprites/widget/scroller_background.png",
    "textures/gui/sprites/widget/checkbox.png",
    "textures/gui/sprites/widget/checkbox_highlighted.png",
    "textures/gui/sprites/widget/checkbox_selected.png",
    "textures/gui/sprites/widget/checkbox_selected_highlighted.png",
    "textures/gui/sprites/friends/friends.png",
    "textures/gui/sprites/icon/language.png",
    "textures/gui/sprites/icon/accessibility.png",
    "textures/gui/sprites/icon/trial_available.png",
    "textures/gui/sprites/tooltip/background.png",
    "textures/gui/sprites/tooltip/frame.png",
];

/// Folder name of the default (unversioned) panorama set: the folder-less
/// faces are the current release's own.
pub const DEFAULT_PANORAMA_SET: &str = crate::assets::download::VERSION;

/// `PressableWidget`'s three nine-slice button sprites (`widget/button*`, each
/// 200x20 with a 3 px border, 1 px for the disabled one).
pub struct Buttons {
    pub normal: Arc<Texture>,
    pub highlighted: Arc<Texture>,
    pub disabled: Arc<Texture>,
}

/// `AbstractSliderButton`'s sprite pair: the 200x20 groove and the 8x20 handle,
/// which has its own hovered art since 1.20.2.
pub struct Sliders {
    pub track: Arc<Texture>,
    pub handle: Arc<Texture>,
    pub handle_highlighted: Arc<Texture>,
}

/// The pack screen's arrow cells (`transferable_list/*`), one 32x32 sprite per
/// action and list side. Vanilla draws each whole over the row's 32 px icon.
pub struct PackIcons {
    pub select: Arc<Texture>,
    pub select_highlighted: Arc<Texture>,
    pub unselect: Arc<Texture>,
    pub unselect_highlighted: Arc<Texture>,
    pub move_up: Arc<Texture>,
    pub move_up_highlighted: Arc<Texture>,
    pub move_down: Arc<Texture>,
    pub move_down_highlighted: Arc<Texture>,
}

pub struct Assets {
    /// Dynamic lookup used for every texture the renderer draws.
    pub textures: Arc<TextureManager>,
    /// Installed resource packs and the applied stack.
    pub packs: Packs,
    /// Project root containing `assets/`.
    pub root: PathBuf,
    pub buttons: Buttons,
    pub sliders: Sliders,
    pub pack_icons: PackIcons,
    /// 26.3 title-screen icon sprites: `gui/sprites/friends/friends.png`,
    /// `gui/sprites/icon/language.png` and `gui/sprites/icon/accessibility.png`.
    pub icon_friends: Arc<Texture>,
    pub icon_language: Arc<Texture>,
    pub icon_accessibility: Arc<Texture>,
    /// `icon/trial_available.png`: the Realms button's animated 8x8 diamond,
    /// six frames of 8x8 stacked in the file.
    pub trial_available: Arc<Texture>,
    /// 26.3's tooltip box: the `tooltip/background` fill and the
    /// `tooltip/frame` outline, both 100x100 nine-slices.
    pub tooltip_background: Arc<Texture>,
    pub tooltip_frame: Arc<Texture>,

    /// 1.21 submenu chrome: the list section's wash and its 2 px separators.
    pub header_separator: Arc<Texture>,
    pub footer_separator: Arc<Texture>,
    pub menu_background: Arc<Texture>,
    pub menu_list_background: Arc<Texture>,
    /// 26.3 `MenuTabBar`'s 130x24 nine-slice tab sprites: plain, selected,
    /// hovered, and selected+hovered.
    pub tab: Arc<Texture>,
    pub tab_selected: Arc<Texture>,
    pub tab_highlighted: Arc<Texture>,
    pub tab_selected_highlighted: Arc<Texture>,
    pub text_field: Arc<Texture>,
    pub text_field_highlighted: Arc<Texture>,
    /// `AbstractScrollArea`'s 6x32 nine-slice pair: the light scroller with its
    /// 1 px bottom/right inset, and the black track behind it.
    pub scroller: Arc<Texture>,
    pub scroller_background: Arc<Texture>,
    /// `Checkbox`'s 20x20 sprites: plain, hovered, selected, selected+hovered.
    pub checkbox: Arc<Texture>,
    pub checkbox_highlighted: Arc<Texture>,
    pub checkbox_selected: Arc<Texture>,
    pub checkbox_selected_highlighted: Arc<Texture>,
    pub logo: Arc<Texture>,
    pub edition: Arc<Texture>,
    /// `misc/unknown_pack.png`: icon for packs without `pack.png`.
    pub unknown_pack: Arc<Texture>,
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
    buttons: Buttons,
    sliders: Sliders,
    pack_icons: PackIcons,
    icon_friends: Arc<Texture>,
    icon_language: Arc<Texture>,
    icon_accessibility: Arc<Texture>,
    trial_available: Arc<Texture>,
    tooltip_background: Arc<Texture>,
    tooltip_frame: Arc<Texture>,
    header_separator: Arc<Texture>,
    footer_separator: Arc<Texture>,
    menu_background: Arc<Texture>,
    menu_list_background: Arc<Texture>,
    tab: Arc<Texture>,
    tab_selected: Arc<Texture>,
    tab_highlighted: Arc<Texture>,
    tab_selected_highlighted: Arc<Texture>,
    text_field: Arc<Texture>,
    text_field_highlighted: Arc<Texture>,
    scroller: Arc<Texture>,
    scroller_background: Arc<Texture>,
    checkbox: Arc<Texture>,
    checkbox_highlighted: Arc<Texture>,
    checkbox_selected: Arc<Texture>,
    checkbox_selected_highlighted: Arc<Texture>,
    logo: Arc<Texture>,
    edition: Arc<Texture>,
    unknown_pack: Arc<Texture>,
    panorama_sets: Vec<PanoramaSet>,
    font: Font,
}

/// Resolve `lang/<code>.json` through the applied pack stack, exactly like a
/// texture, so a pack can retranslate the game, tooltips included. Only the
/// two locales the manager keeps (the selected one and `en_us`) are read; the
/// rest of the 145 files stay on disk as before.
fn load_pack_strings(textures: &TextureManager, lang: &mut LanguageManager) {
    let mut codes = vec![lang.current().to_owned()];
    if codes[0] != "en_us" {
        codes.push("en_us".to_owned());
    }
    for code in codes {
        let path = format!("lang/{code}.json");
        let strings = textures.bytes(&path).and_then(|bytes| {
            match crate::assets::lang::parse_bytes(&bytes) {
                Ok(strings) => Some(strings),
                Err(err) => {
                    eprintln!("[lang] {path}: {err}");
                    None
                }
            }
        });
        lang.set_strings(&code, strings);
    }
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
            buttons: resolved.buttons,
            sliders: resolved.sliders,
            pack_icons: resolved.pack_icons,
            icon_friends: resolved.icon_friends,
            icon_language: resolved.icon_language,
            icon_accessibility: resolved.icon_accessibility,
            trial_available: resolved.trial_available,
            tooltip_background: resolved.tooltip_background,
            tooltip_frame: resolved.tooltip_frame,

            header_separator: resolved.header_separator,
            footer_separator: resolved.footer_separator,
            menu_background: resolved.menu_background,
            menu_list_background: resolved.menu_list_background,
            tab: resolved.tab,
            tab_selected: resolved.tab_selected,
            tab_highlighted: resolved.tab_highlighted,
            tab_selected_highlighted: resolved.tab_selected_highlighted,
            text_field: resolved.text_field,
            text_field_highlighted: resolved.text_field_highlighted,
            scroller: resolved.scroller,
            scroller_background: resolved.scroller_background,
            checkbox: resolved.checkbox,
            checkbox_highlighted: resolved.checkbox_highlighted,
            checkbox_selected: resolved.checkbox_selected,
            checkbox_selected_highlighted: resolved.checkbox_selected_highlighted,
            logo: resolved.logo,
            edition: resolved.edition,
            unknown_pack: resolved.unknown_pack,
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
        self.buttons = resolved.buttons;
        self.sliders = resolved.sliders;
        self.pack_icons = resolved.pack_icons;
        // The title's icon buttons are pack art too: High Contrast swaps all
        // three sprites, so they have to follow a pack change like any other
        // texture.
        self.icon_friends = resolved.icon_friends;
        self.icon_language = resolved.icon_language;
        self.icon_accessibility = resolved.icon_accessibility;
        self.trial_available = resolved.trial_available;
        self.tooltip_background = resolved.tooltip_background;
        self.tooltip_frame = resolved.tooltip_frame;

        self.header_separator = resolved.header_separator;
        self.footer_separator = resolved.footer_separator;
        self.menu_background = resolved.menu_background;
        self.menu_list_background = resolved.menu_list_background;
        self.tab = resolved.tab;
        self.tab_selected = resolved.tab_selected;
        self.tab_highlighted = resolved.tab_highlighted;
        self.tab_selected_highlighted = resolved.tab_selected_highlighted;
        self.text_field = resolved.text_field;
        self.text_field_highlighted = resolved.text_field_highlighted;
        self.scroller = resolved.scroller;
        self.scroller_background = resolved.scroller_background;
        self.checkbox = resolved.checkbox;
        self.checkbox_highlighted = resolved.checkbox_highlighted;
        self.checkbox_selected = resolved.checkbox_selected;
        self.checkbox_selected_highlighted = resolved.checkbox_selected_highlighted;
        self.logo = resolved.logo;
        self.edition = resolved.edition;
        self.unknown_pack = resolved.unknown_pack;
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
        // textures through the same reload, and its language files follow the
        // same stack as everything else.
        self.sounds = load_sounds(&self.textures);
        self.load_pack_language();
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

    /// A string not every language file carries (tooltips). The applied packs
    /// are part of the lookup, so a pack can add, retranslate or drop one;
    /// `None` means nothing translates the key.
    pub fn tooltip(&self, key: &str) -> Option<String> {
        self.lang.text_opt(key)
    }

    /// Switch the language and re-resolve its file through the pack stack, so
    /// a pack's translation of the new locale is used instead of the vanilla
    /// file parsed at startup.
    pub fn set_language(&mut self, code: &str) -> bool {
        if !self.lang.set_locale(code) {
            return false;
        }
        self.load_pack_language();
        true
    }

    /// Language files are resources too, so they follow the same stack as the
    /// textures (see [`load_pack_strings`]).
    fn load_pack_language(&mut self) {
        load_pack_strings(&self.textures, &mut self.lang);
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
        let description: Cow<'a, str> = match pack.description_key {
            Some(key) => Cow::Owned(self.text(key)),
            None => Cow::Borrowed(pack.description.as_str()),
        };
        // `PackSource.BUILTIN` decorates a description with the source name
        // (`pack.nameAndSource` = "%s (%s)"), which is why the game's own
        // packs read "... (built-in)".
        if pack.builtin {
            return Cow::Owned(format!(
                "{} ({})",
                description,
                self.text("pack.source.builtin")
            ));
        }
        description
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
    let panorama_sets = find_panorama_sets(root);
    let texture = |path: &str| textures.texture_required(path);
    let buttons = Buttons {
        normal: texture("textures/gui/sprites/widget/button.png")?,
        highlighted: texture("textures/gui/sprites/widget/button_highlighted.png")?,
        disabled: texture("textures/gui/sprites/widget/button_disabled.png")?,
    };
    let sliders = Sliders {
        track: texture("textures/gui/sprites/widget/slider.png")?,
        handle: texture("textures/gui/sprites/widget/slider_handle.png")?,
        handle_highlighted: texture(
            "textures/gui/sprites/widget/slider_handle_highlighted.png",
        )?,
    };
    let pack_icons = PackIcons {
        select: texture("textures/gui/sprites/transferable_list/select.png")?,
        select_highlighted: texture(
            "textures/gui/sprites/transferable_list/select_highlighted.png",
        )?,
        unselect: texture("textures/gui/sprites/transferable_list/unselect.png")?,
        unselect_highlighted: texture(
            "textures/gui/sprites/transferable_list/unselect_highlighted.png",
        )?,
        move_up: texture("textures/gui/sprites/transferable_list/move_up.png")?,
        move_up_highlighted: texture(
            "textures/gui/sprites/transferable_list/move_up_highlighted.png",
        )?,
        move_down: texture("textures/gui/sprites/transferable_list/move_down.png")?,
        move_down_highlighted: texture(
            "textures/gui/sprites/transferable_list/move_down_highlighted.png",
        )?,
    };
    Ok(Resolved {
        buttons,
        sliders,
        pack_icons,
        icon_friends: texture("textures/gui/sprites/friends/friends.png")?,
        icon_language: texture("textures/gui/sprites/icon/language.png")?,
        icon_accessibility: texture("textures/gui/sprites/icon/accessibility.png")?,
        trial_available: texture("textures/gui/sprites/icon/trial_available.png")?,
        tooltip_background: texture("textures/gui/sprites/tooltip/background.png")?,
        tooltip_frame: texture("textures/gui/sprites/tooltip/frame.png")?,

        header_separator: texture("textures/gui/header_separator.png")?,
        footer_separator: texture("textures/gui/footer_separator.png")?,
        menu_background: texture("textures/gui/menu_background.png")?,
        menu_list_background: texture("textures/gui/menu_list_background.png")?,
        tab: texture("textures/gui/sprites/widget/tab.png")?,
        tab_selected: texture("textures/gui/sprites/widget/tab_selected.png")?,
        tab_highlighted: texture("textures/gui/sprites/widget/tab_highlighted.png")?,
        tab_selected_highlighted: texture(
            "textures/gui/sprites/widget/tab_selected_highlighted.png",
        )?,
        text_field: texture("textures/gui/sprites/widget/text_field.png")?,
        text_field_highlighted: texture(
            "textures/gui/sprites/widget/text_field_highlighted.png",
        )?,
        scroller: texture("textures/gui/sprites/widget/scroller.png")?,
        scroller_background: texture("textures/gui/sprites/widget/scroller_background.png")?,
        checkbox: texture("textures/gui/sprites/widget/checkbox.png")?,
        checkbox_highlighted: texture("textures/gui/sprites/widget/checkbox_highlighted.png")?,
        checkbox_selected: texture("textures/gui/sprites/widget/checkbox_selected.png")?,
        checkbox_selected_highlighted: texture(
            "textures/gui/sprites/widget/checkbox_selected_highlighted.png",
        )?,
        logo: texture("textures/gui/title/minecraft.png")?,
        edition: texture("textures/gui/title/edition.png")?,
        unknown_pack: texture("textures/misc/unknown_pack.png")?,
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
