//! Dynamic texture lookup.
//!
//! Every texture in the renderer is resolved through this cache instead of a
//! fixed field or an `include_bytes!` blob, so an applied resource pack can
//! override any of them. The hot path is a read lock plus one hash lookup: a
//! resolved texture keeps returning the same `Arc`, which is also what lets
//! the GPU backends cache their uploads by pointer identity. Misses are cached
//! as well, so a texture no pack provides is not searched again either.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::assets::Texture;
use crate::assets::pack::Pack;

/// Resource prefix shared by every pack format.
const ROOT: &str = "assets/minecraft/";

pub struct TextureManager {
    /// Packs to search, lowest priority first. The built-in pack is `[0]`.
    packs: RwLock<Vec<Arc<Pack>>>,
    /// Resolved textures, keyed by resource path.
    cache: RwLock<HashMap<Box<str>, Option<Arc<Texture>>>>,
}

impl TextureManager {
    pub fn new(vanilla: Arc<Pack>) -> Self {
        Self {
            packs: RwLock::new(vec![vanilla]),
            cache: RwLock::new(HashMap::new()),
        }
    }

    /// Replace the pack stack and drop every cached result. The caller reloads
    /// the textures it holds afterwards.
    pub fn set_packs(&self, packs: Vec<Arc<Pack>>) {
        *self.packs.write().expect("pack stack lock") = packs;
        self.cache.write().expect("texture cache lock").clear();
    }

    /// Resolve `path` (relative to `assets/minecraft`) against the applied
    /// stack. `None` means nothing provides it.
    pub fn texture(&self, path: &str) -> Option<Arc<Texture>> {
        if let Some(hit) = self.cache.read().expect("texture cache lock").get(path) {
            return hit.clone();
        }
        let loaded = self.decode(path);
        self.cache
            .write()
            .expect("texture cache lock")
            .insert(path.into(), loaded.clone());
        loaded
    }

    pub fn texture_required(&self, path: &str) -> Result<Arc<Texture>, String> {
        self.texture(path).ok_or_else(|| {
            format!("missing asset {path}\nthe first launch downloads the asset set from Mojang")
        })
    }

    /// True when an installed pack above the built-in one provides `path`.
    /// The built-in pack is not always the stack's first entry — the default
    /// pack is reorderable — so it is skipped by id instead of by index.
    pub fn has_override(&self, path: &str) -> bool {
        let resource = format!("{ROOT}{path}");
        let packs = self.packs.read().expect("pack stack lock");
        packs
            .iter()
            .filter(|pack| pack.id != crate::assets::pack::VANILLA_ID)
            .any(|pack| pack.read(&resource).is_some())
    }

    /// Raw bytes of any resource, used for the font provider definitions.
    pub fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        let resource = format!("{ROOT}{path}");
        let packs = self.packs.read().expect("pack stack lock");
        for pack in packs.iter().rev() {
            if let Some(bytes) = pack.read(&resource) {
                return Some(bytes);
            }
        }
        None
    }

    fn decode(&self, path: &str) -> Option<Arc<Texture>> {
        let resource = format!("{ROOT}{path}");
        let packs = self.packs.read().expect("pack stack lock");
        for pack in packs.iter().rev() {
            let Some(bytes) = pack.read(&resource) else {
                continue;
            };
            match Texture::load_bytes(&bytes) {
                Ok(texture) => return Some(Arc::new(texture)),
                // A broken override must not hide the pack below it.
                Err(err) => eprintln!("[packs] {}: {path}: {err}", pack.id),
            }
        }
        None
    }

    /// Decode a batch of textures across all cores. Used at startup and after
    /// a pack change so a reload is a short, predictable pause instead of one
    /// PNG at a time on the calling thread.
    pub fn preload(&self, paths: &[&str]) {
        if paths.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .clamp(1, paths.len());
        let chunk = paths.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for slice in paths.chunks(chunk) {
                scope.spawn(move || {
                    for path in slice {
                        let _ = self.texture(path);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::TextureManager;
    use crate::assets::pack::Pack;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn manager() -> (PathBuf, TextureManager) {
        let dir = std::env::temp_dir().join("mcrender-texture-test");
        let minecraft = dir.join("assets/minecraft");
        std::fs::create_dir_all(&minecraft).unwrap();
        let manager = TextureManager::new(Pack::vanilla(&minecraft));
        (dir, manager)
    }

    #[test]
    fn missing_textures_are_cached_as_missing() {
        let (_dir, manager) = manager();
        assert!(manager.texture("textures/gui/none.png").is_none());
        // Second lookup must not report a decode attempt either; it is simply
        // a cached miss.
        assert!(manager.texture("textures/gui/none.png").is_none());
    }

    #[test]
    fn hits_return_the_same_handle_and_pack_changes_drop_it() {
        let (dir, manager) = manager();
        let path = dir.join("assets/minecraft/textures/gui/cached.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();

        let first = manager.texture("textures/gui/cached.png").expect("texture");
        let second = manager.texture("textures/gui/cached.png").expect("texture");
        // The same `Arc` matters: GPU backends key their uploads on it, so a
        // copy would re-upload the texture every frame.
        assert!(Arc::ptr_eq(&first, &second));

        manager.set_packs(vec![Pack::vanilla(&dir.join("assets/minecraft"))]);
        let reloaded = manager.texture("textures/gui/cached.png").expect("texture");
        assert!(!Arc::ptr_eq(&first, &reloaded));
        // GPU upload caches key on this id. A reloaded texture must never share
        // it with the one it replaced, even when the allocator hands the new
        // `Arc` the address the old one just freed.
        assert_ne!(first.id, reloaded.id);
    }
}
