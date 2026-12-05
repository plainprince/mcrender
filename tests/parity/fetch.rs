//! Download vanilla's runtime (client jar, libraries, natives, asset objects)
//! into `parity/vanilla`, the same layout the launcher uses.
//!
//! Mojang's Linux natives are x86_64-only. On aarch64 the harness fetches
//! LWJGL's `natives-linux-arm64` builds from Maven Central instead, which is
//! what arm64 patched launchers such as Prism do.

#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

pub type Result<T> = std::result::Result<T, String>;

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const OBJECT_URL: &str = "https://resources.download.minecraft.net";
const MAVEN: &str = "https://repo1.maven.org/maven2";
const MAX_BODY: u64 = 512 * 1024 * 1024;

pub struct Runtime {
    pub version: String,
    pub classpath: Vec<PathBuf>,
    pub natives: PathBuf,
    pub assets_dir: PathBuf,
    pub asset_index: String,
    pub main_class: String,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into()
}

fn http(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let mut response = agent
        .get(url)
        .call()
        .map_err(|err| format!("{url}: {err}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|err| format!("{url}: {err}"))
}

fn cached_json(agent: &ureq::Agent, url: &str, path: &Path) -> Result<Value> {
    if let Ok(bytes) = fs::read(path) {
        if let Ok(value) = serde_json::from_slice(&bytes) {
            return Ok(value);
        }
    }
    let bytes = http(agent, url)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    fs::write(path, &bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|err| format!("{url}: {err}"))
}

fn download(agent: &ureq::Agent, url: &str, path: &Path) -> Result<()> {
    if path.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(());
    }
    let bytes = http(agent, url)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    fs::write(path, &bytes).map_err(|err| format!("{}: {err}", path.display()))
}

/// Evaluate a launcher rule list for Linux.
fn rules_allow(rules: &Value) -> bool {
    let Some(list) = rules.as_array() else {
        return true;
    };
    if list.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in list {
        let mut applies = true;
        if let Some(os) = rule.get("os") {
            if let Some(name) = os.get("name").and_then(Value::as_str) {
                applies &= name == "linux";
            }
            if let Some(arch) = os.get("arch").and_then(Value::as_str) {
                applies &= arch == "x86_64" || arch == "amd64";
            }
        }
        // Demo / custom resolution features are never requested.
        if rule.get("features").is_some() {
            applies = false;
        }
        if applies {
            allowed = rule.get("action").and_then(Value::as_str) == Some("allow");
        }
    }
    allowed
}

fn extract_natives(jar: &Path, natives: &Path, arm64: bool) -> Result<()> {
    let file = File::open(jar).map_err(|err| format!("{}: {err}", jar.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| format!("{}: {err}", jar.display()))?;
    fs::create_dir_all(natives).map_err(|err| format!("{}: {err}", natives.display()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| format!("{}: {err}", jar.display()))?;
        let name = entry.name().to_owned();
        if name.ends_with('/') || name.starts_with("META-INF") {
            continue;
        }
        let is_library = name.ends_with(".so")
            || name.ends_with(".dylib")
            || name.ends_with(".dll")
            || name.contains(".so.");
        if !is_library {
            continue;
        }
        if name.contains("linux/arm64") && !arm64 {
            continue;
        }
        if name.contains("linux/x64") && arm64 {
            continue;
        }
        let target = natives.join(Path::new(&name).file_name().unwrap_or_default());
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|err| format!("{}: {err}", jar.display()))?;
        let mut output = File::create(&target).map_err(|err| format!("{}: {err}", target.display()))?;
        output
            .write_all(&bytes)
            .map_err(|err| format!("{}: {err}", target.display()))?;
    }
    Ok(())
}

/// The arm64 build of a Mojang natives jar, from Maven Central.
fn arm64_natives(work: &Path, artifact_path: &str) -> Option<PathBuf> {
    // org/lwjgl/<module>/<version>/<module>-<version>-natives-linux.jar
    let parts: Vec<&str> = artifact_path.split('/').collect();
    if parts.len() < 5 || parts[0] != "org" || parts[1] != "lwjgl" {
        return None;
    }
    let (module, version) = (parts[2], parts[3]);
    let mut candidates = vec![version];
    if version.contains("mojang") {
        candidates.push(version.split('-').next().unwrap_or(version));
    }
    let cache = work.join("vanilla").join("libraries-arm64");
    let agent = agent();
    for candidate in candidates {
        let name = format!("{module}-{candidate}-natives-linux-arm64.jar");
        let path = cache.join(&name);
        let url = format!("{MAVEN}/org/lwjgl/{module}/{candidate}/{name}");
        if download(&agent, &url, &path).is_ok() {
            return Some(path);
        }
    }
    None
}

pub fn fetch(work: &Path, version: &str) -> Result<Runtime> {
    let vanilla = work.join("vanilla");
    fs::create_dir_all(&vanilla).map_err(|err| format!("{}: {err}", vanilla.display()))?;
    let agent = agent();

    let manifest = cached_json(&agent, MANIFEST_URL, &vanilla.join("manifest.json"))?;
    let version = if version == "latest" {
        manifest["latest"]["release"]
            .as_str()
            .unwrap_or("26.3")
            .to_owned()
    } else {
        version.to_owned()
    };
    let entry = manifest["versions"]
        .as_array()
        .and_then(|versions| {
            versions
                .iter()
                .find(|entry| entry["id"].as_str() == Some(version.as_str()))
        })
        .ok_or_else(|| format!("{version} is not in the version manifest"))?;
    let url = entry["url"]
        .as_str()
        .ok_or_else(|| format!("{version} has no metadata url"))?;
    let meta = cached_json(&agent, url, &vanilla.join(format!("version-{version}.json")))?;

    let libraries = vanilla.join("libraries");
    let natives = vanilla.join("natives");
    fs::create_dir_all(&natives).map_err(|err| format!("{}: {err}", natives.display()))?;
    let mut classpath = Vec::new();

    let empty = Vec::new();
    let library_list = meta["libraries"].as_array().unwrap_or(&empty);
    for library in library_list {
        if !rules_allow(library.get("rules").unwrap_or(&Value::Null)) {
            continue;
        }
        let downloads = library.get("downloads").unwrap_or(&Value::Null);
        let mut artifact = downloads.get("artifact").cloned();
        let classifier = library
            .get("natives")
            .and_then(|natives| natives.get("linux"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(classifier) = &classifier {
            artifact = downloads
                .get("classifiers")
                .and_then(|classifiers| classifiers.get(classifier))
                .cloned();
        }
        let Some(artifact) = artifact else {
            continue;
        };
        let path = artifact["path"].as_str().unwrap_or_default().to_owned();
        let url = artifact["url"].as_str().unwrap_or_default();
        if path.is_empty() || url.is_empty() {
            continue;
        }
        let dest = libraries.join(&path);
        download(&agent, url, &dest)?;
        if classifier.is_some() || path.contains("-natives-") {
            extract_natives(&dest, &natives, false)?;
        } else {
            classpath.push(dest);
        }
    }

    if std::env::consts::ARCH == "aarch64" {
        // Replace the x86_64 Linux natives with arm64 builds.
        if let Ok(entries) = fs::read_dir(&natives) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("so") {
                    let _ = fs::remove_file(path);
                }
            }
        }
        for library in library_list {
            if !rules_allow(library.get("rules").unwrap_or(&Value::Null)) {
                continue;
            }
            let Some(path) = library
                .get("downloads")
                .and_then(|downloads| downloads.get("artifact"))
                .and_then(|artifact| artifact.get("path"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            if !path.contains("-natives-linux") {
                continue;
            }
            let Some(jar) = arm64_natives(work, path) else {
                eprintln!("[parity] no arm64 build of {path}; skipping");
                continue;
            };
            extract_natives(&jar, &natives, true)?;
            classpath.push(jar);
        }
    }

    let client = meta["downloads"]["client"]
        .clone();
    let client_url = client["url"]
        .as_str()
        .ok_or("the version metadata has no client download")?;
    let client_jar = vanilla.join(format!("client-{version}.jar"));
    download(&agent, client_url, &client_jar)?;
    classpath.push(client_jar.clone());

    let index = meta["assetIndex"].clone();
    let index_id = index["id"]
        .as_str()
        .ok_or("the version metadata has no asset index")?;
    let index_url = index["url"]
        .as_str()
        .ok_or("the version metadata has no asset index url")?;
    let assets = vanilla.join("assets");
    let index_path = assets.join("indexes").join(format!("{index_id}.json"));
    let index = cached_json(&agent, index_url, &index_path)?;
    if index.get("virtual").is_some() {
        return Err("virtual asset indexes are not supported by this harness".to_owned());
    }

    let empty = serde_json::Map::new();
    let objects = index["objects"].as_object().unwrap_or(&empty);
    let mut wanted = 0;
    for (name, object) in objects {
        // The vanilla pack is discovered through the index, so everything
        // except the bulk audio and the locale files is fetched (~18 MB).
        if name.starts_with("minecraft/sounds/") {
            continue;
        }
        if name.starts_with("minecraft/lang/") && name != "minecraft/lang/en_us.json" {
            continue;
        }
        let Some(hash) = object["hash"].as_str() else {
            continue;
        };
        let dest = assets.join("objects").join(&hash[..2]).join(hash);
        let url = format!("{OBJECT_URL}/{}/{}", &hash[..2], hash);
        download(&agent, &url, &dest)?;
        wanted += 1;
    }

    if !client_jar.is_file() {
        return Err("client jar download failed".to_owned());
    }
    if !natives.is_dir() || fs::read_dir(&natives).map(|mut d| d.next().is_none()).unwrap_or(true) {
        return Err(format!(
            "no native libraries were extracted into {}",
            natives.display()
        ));
    }
    eprintln!(
        "[parity] vanilla {version}: {} classpath jars, {wanted} asset objects",
        classpath.len()
    );

    Ok(Runtime {
        version,
        classpath,
        natives,
        assets_dir: assets,
        asset_index: index_id.to_owned(),
        main_class: meta["mainClass"]
            .as_str()
            .unwrap_or("net.minecraft.client.main.Main")
            .to_owned(),
    })
}
