//! Vanilla language files (`assets/minecraft/lang/<code>.json`).
//!
//! Keys resolve against the selected locale and fall back to `en_us` and then
//! to the key itself, exactly like `LanguageManager`. Value formatting follows
//! the vanilla translation format: `%s`, `%1$s` and `%%`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Language {
    pub code: String,
    pub name: String,
    pub region: String,
}

impl Language {
    /// `LanguageInfo.getDisplayText`.
    pub fn display(&self) -> String {
        if self.region.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.region)
        }
    }
}

/// Only the locale in use (and `en_us`, the fallback) is parsed. Parsing all
/// 145 locale files eagerly cost ~300 MB of hash maps for strings the UI never
/// shows; their names and regions alone are enough for the Language list, so
/// those are pulled out of the file text without a full JSON parse.
pub struct LanguageManager {
    /// Path of every locale, by code.
    files: HashMap<String, PathBuf>,
    /// Parsed strings, for `en_us` and whatever locale was selected last.
    translations: HashMap<String, HashMap<String, String>>,
    current: String,
    pub languages: Vec<Language>,
}

impl LanguageManager {
    pub fn load(root: &Path) -> Result<Self, String> {
        let directory = root.join("assets/minecraft/lang");
        let entries = std::fs::read_dir(&directory)
            .map_err(|err| format!("{}: {err}", directory.display()))?;
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for entry in entries {
            let path = entry.map_err(|err| err.to_string())?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(code) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            files.push((code.to_owned(), path));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let Some(en_us_path) = files
            .iter()
            .find(|(code, _)| code == "en_us")
            .map(|(_, path)| path.clone())
        else {
            return Err(format!(
                "missing {} (the first launch downloads them from Mojang)",
                directory.join("en_us.json").display()
            ));
        };

        let mut languages = Vec::with_capacity(files.len());
        for (code, path) in &files {
            let raw = std::fs::read_to_string(path)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            let name = json_string_after(&raw, "language.name").unwrap_or_else(|| code.clone());
            let region = json_string_after(&raw, "language.region").unwrap_or_default();
            languages.push(Language {
                code: code.clone(),
                name,
                region,
            });
        }
        // `LanguageManager.getLanguages()` is a `TreeMap` keyed by locale code,
        // so the screen lists them in code order (`en_gb`, `en_nz`, `en_pt`,
        // `en_ud`, `en_us`, `enp`, `enws`, ...). Sorting by display name instead
        // put "English (United Kingdom)" after "English (New Zealand)" and
        // moved every locale that is not in English out of its vanilla row.
        languages.sort_by(|a, b| a.code.cmp(&b.code));

        let mut translations = HashMap::new();
        translations.insert("en_us".to_owned(), parse_file(&en_us_path)?);

        Ok(Self {
            files: files.into_iter().collect(),
            translations,
            current: "en_us".to_owned(),
            languages,
        })
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    /// Returns false when the locale has no language file. A locale is parsed
    /// the first time it is selected, then kept alongside `en_us`.
    pub fn set_locale(&mut self, code: &str) -> bool {
        let Some(path) = self.files.get(code).cloned() else {
            return false;
        };
        if !self.translations.contains_key(code) {
            match parse_file(&path) {
                Ok(map) => {
                    self.translations.insert(code.to_owned(), map);
                }
                Err(err) => {
                    eprintln!("[lang] {err}");
                    return false;
                }
            }
        }
        self.current = code.to_owned();
        // Drop the previous locale; keeping every locale ever visited would
        // grow again with each trip through the Language screen.
        let current = self.current.clone();
        self.translations
            .retain(|code, _| code == "en_us" || *code == current);
        true
    }

    fn raw(&self, key: &str) -> Option<&str> {
        // The selected locale wins, then the current English strings, then the
        // 1.20.1 `en_us` fallback, then the key itself.
        if self.current != "en_us" {
            if let Some(text) = self.translations.get(&self.current).and_then(|map| map.get(key)) {
                return Some(text);
            }
        }
        if let Some(text) = current_english(key) {
            return Some(text);
        }
        self.translations.get("en_us")?.get(key).map(String::as_str)
    }

    pub fn text(&self, key: &str) -> String {
        self.raw(key).unwrap_or(key).to_owned()
    }

    /// The translated string, or `None` when no loaded language file has the
    /// key. Optional strings (tooltips) use this instead of [`Self::text`], so
    /// an untranslated key is never drawn as its own name.
    pub fn text_opt(&self, key: &str) -> Option<String> {
        self.raw(key).map(str::to_owned)
    }

    /// Replace the strings for `code` with the file the applied pack stack
    /// resolved. `None` keeps whatever is loaded, so a pack cannot blank a
    /// locale by shipping a broken file (`parse_bytes` already reported it).
    pub fn set_strings(&mut self, code: &str, strings: Option<HashMap<String, String>>) {
        if let Some(strings) = strings {
            self.translations.insert(code.to_owned(), strings);
        }
    }

    pub fn format(&self, key: &str, args: &[&str]) -> String {
        format_args(self.raw(key).unwrap_or(key), args)
    }
}

/// Strings added to or renamed in `assets/minecraft/lang/en_us.json` after
/// 1.20.1, copied from Mojang's current language files (1.21.11 and 26.4),
/// the versions the chrome comes from. 1.20.1's language files have no UI
/// row and no Music Frequency/Music Toast rows at all, still call the
/// narrator and the mobs by their old names, and call the closed captions
/// toggle differently, so the English fallback prefers these values. A
/// selected locale still wins over this table and the pack's own strings
/// therefore keep their translation.
const CURRENT_EN: &[(&str, &str)] = &[
    ("soundCategory.voice", "Narrator/Voice"),
    ("soundCategory.hostile", "Hostile Mobs"),
    ("soundCategory.neutral", "Friendly Mobs"),
    ("soundCategory.ui", "UI"),
    ("options.showSubtitles", "Closed Captions"),
    ("options.music_frequency", "Music Frequency"),
    ("options.music_frequency.default", "Default"),
    ("options.music_frequency.frequent", "Frequent"),
    ("options.music_frequency.constant", "Constant"),
    ("options.musicToast", "Music Toast"),
    ("options.musicToast.never", "Never"),
    ("options.musicToast.pauseMenu", "Pause Menu"),
    ("options.musicToast.pauseMenuAndToast", "Pause Menu and Toast"),
];

fn current_english(key: &str) -> Option<&'static str> {
    CURRENT_EN
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, text)| *text)
}

fn parse_file(path: &Path) -> Result<HashMap<String, String>, String> {
    let raw = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    parse_bytes(&raw).map_err(|err| format!("{}: {err}", path.display()))
}

/// Parse a language file's bytes. Resource-pack files are read through the
/// pack stack, so the startup loader and the pack reload share this.
pub fn parse_bytes(raw: &[u8]) -> Result<HashMap<String, String>, serde_json::Error> {
    serde_json::from_slice(raw)
}

/// Value of a top-level `"key": "string"` pair, without parsing the whole
/// file. Used for the two `language.*` keys that fill the language list.
fn json_string_after(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = raw.find(&needle)? + needle.len();
    let mut chars = raw[start..].chars();
    loop {
        match chars.next()? {
            ':' | ' ' | '\t' | '\r' | '\n' => continue,
            '"' => break,
            _ => return None,
        }
    }
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            ch => out.push(ch),
        }
    }
    None
}

/// `String.format`-style substitution for the subset used by lang files.
pub fn format_args(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    let mut next_arg = 0;
    while index < chars.len() {
        if chars[index] != '%' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        if index + 1 < chars.len() && chars[index + 1] == '%' {
            out.push('%');
            index += 2;
            continue;
        }
        let start = index + 1;
        let mut cursor = start;
        while cursor < chars.len() && chars[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let positional = cursor > start && cursor < chars.len() && chars[cursor] == '$';
        let arg_index = if positional {
            let digits: String = chars[start..cursor].iter().collect();
            cursor += 1; // '$'
            digits
                .parse::<usize>()
                .ok()
                .and_then(|position| position.checked_sub(1))
        } else {
            None
        };
        if cursor < chars.len() && chars[cursor] == 's' {
            let chosen = arg_index.unwrap_or(next_arg);
            if let Some(arg) = args.get(chosen) {
                out.push_str(arg);
            }
            if arg_index.is_none() {
                next_arg += 1;
            }
            index = cursor + 1;
        } else {
            // Unknown conversion: reproduce it verbatim.
            out.push('%');
            index += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{format_args, LanguageManager};
    use std::collections::HashMap;

    fn manager(strings: &[(&str, &str)]) -> LanguageManager {
        let map: HashMap<String, String> = strings
            .iter()
            .map(|(key, text)| ((*key).to_owned(), (*text).to_owned()))
            .collect();
        LanguageManager {
            files: HashMap::new(),
            translations: HashMap::from([("en_us".to_owned(), map)]),
            current: "en_us".to_owned(),
            languages: Vec::new(),
        }
    }

    /// Tooltips ask for a string that may simply not exist; they must not get
    /// the key back, unlike the mandatory UI strings `text` serves.
    #[test]
    fn optional_strings_are_missing_instead_of_returning_their_key() {
        let manager = manager(&[("options.graphicsApi.tooltip", "Which API")]);
        assert_eq!(
            manager.text_opt("options.graphicsApi.tooltip").as_deref(),
            Some("Which API")
        );
        assert_eq!(manager.text_opt("options.fov.tooltip"), None);
        assert_eq!(manager.text("options.fov.tooltip"), "options.fov.tooltip");
    }

    /// A pack's language file replaces the vanilla one for that locale, so it
    /// can retranslate an existing tooltip and add one for a row vanilla left
    /// silent.
    #[test]
    fn pack_strings_replace_the_loaded_file() {
        let mut manager = manager(&[("options.graphicsApi.tooltip", "vanilla")]);
        manager.set_strings(
            "en_us",
            Some(HashMap::from([
                ("options.graphicsApi.tooltip".to_owned(), "pack".to_owned()),
                ("options.fov.tooltip".to_owned(), "pack only".to_owned()),
            ])),
        );
        assert_eq!(
            manager.text_opt("options.graphicsApi.tooltip").as_deref(),
            Some("pack")
        );
        assert_eq!(
            manager.text_opt("options.fov.tooltip").as_deref(),
            Some("pack only")
        );
        // A missing or broken pack file leaves the loaded locale alone.
        manager.set_strings("en_us", None);
        assert_eq!(
            manager.text_opt("options.graphicsApi.tooltip").as_deref(),
            Some("pack")
        );
    }

    /// The whole path a tooltip takes: `lang/<code>.json` from the applied pack
    /// stack, over the vanilla file on disk.
    #[test]
    fn pack_language_files_resolve_through_the_pack_stack() {
        use crate::assets::pack::Pack;
        use crate::assets::texture::TextureManager;

        let dir = std::env::temp_dir().join("mcrender-lang-pack-test");
        let minecraft = dir.join("assets/minecraft");
        std::fs::create_dir_all(minecraft.join("lang")).unwrap();
        std::fs::write(
            minecraft.join("lang/en_us.json"),
            r#"{"gui.done":"Done","options.graphicsApi.tooltip":"vanilla"}"#,
        )
        .unwrap();
        let pack_lang = dir.join("pack/assets/minecraft/lang");
        std::fs::create_dir_all(&pack_lang).unwrap();
        std::fs::write(
            pack_lang.join("en_us.json"),
            r#"{"gui.done":"Done","options.graphicsApi.tooltip":"pack","options.fov.tooltip":"pack only"}"#,
        )
        .unwrap();

        let vanilla = Pack::vanilla(&minecraft);
        let textures = TextureManager::new(vanilla.clone());
        textures.set_packs(vec![
            vanilla,
            Pack::directory(&dir.join("pack")).unwrap(),
        ]);
        let mut manager = LanguageManager::load(&dir).unwrap();
        crate::assets::load_pack_strings(&textures, &mut manager);

        assert_eq!(
            manager.text_opt("options.graphicsApi.tooltip").as_deref(),
            Some("pack")
        );
        // A row vanilla leaves without a tooltip gains one from the pack.
        assert_eq!(
            manager.text_opt("options.fov.tooltip").as_deref(),
            Some("pack only")
        );
        // And the rest of the file still resolves as before.
        assert_eq!(manager.text_opt("gui.done").as_deref(), Some("Done"));
    }

    #[test]
    fn language_metadata_is_read_without_parsing_the_file() {
        let raw = r#"{"gui.done": "Done", "language.name": "Deutsch", "language.region": "Deutschland"}"#;
        assert_eq!(
            super::json_string_after(raw, "language.name").as_deref(),
            Some("Deutsch")
        );
        assert_eq!(
            super::json_string_after(raw, "language.region").as_deref(),
            Some("Deutschland")
        );
        assert_eq!(super::json_string_after(raw, "language.missing"), None);
        // Escapes, including `\uXXXX`, decode the way the JSON parser would.
        let escaped = r#"{"language.name": "Srpski (\u041b\u0430\u0442\u0438\u043d\u0438\u0446\u0430)"}"#;
        assert_eq!(
            super::json_string_after(escaped, "language.name").as_deref(),
            Some("Srpski (Латиница)")
        );
    }

    #[test]
    fn formats_sequential_and_positional() {
        assert_eq!(format_args("%s fps", &["120"]), "120 fps");
        assert_eq!(format_args("100%% accurate", &[]), "100% accurate");
        assert_eq!(
            format_args("%1$s (%2$s)", &["English", "United States"]),
            "English (United States)"
        );
        assert_eq!(format_args("%s %s", &["a", "b"]), "a b");
    }
}
