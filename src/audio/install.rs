//! Install OpenAL Soft when the system has no OpenAL.
//!
//! The renderer loads OpenAL at run time ([`crate::audio::openal`]), so a
//! machine without it plays through ALSA instead. This module fills that gap
//! on the first launch: it downloads one build once into
//! `<assets_root>/openal/`, and the loader then uses that copy exactly like a
//! system one. A machine that already has OpenAL never touches the network.
//!
//! - Linux takes Debian's `libopenal1`: OpenAL Soft's own binary release
//!   only ships Windows DLLs, and a distribution package is the build every
//!   other application on the machine links against. A `.deb` is an `ar`
//!   container around a `data.tar.xz` and needs no root to unpack, only the
//!   archiver the machine already has (`dpkg-deb`, `bsdtar` or `ar` + `tar`).
//! - Windows takes `soft_oal.dll` out of the official OpenAL Soft zip.
//! - macOS always ships `OpenAL.framework`, so nothing is downloaded.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::audio::openal;

/// OpenAL Soft's binary release: the Windows DLLs (and the tools).
const WINDOWS_ZIP: &str = "https://openal-soft.org/openal-binaries/openal-soft-1.25.2-bin.zip";

/// Debian's `libopenal1` 1.24.2, built from the same OpenAL Soft release,
/// with one package per architecture.
const LINUX_DEB: &str = "http://deb.debian.org/debian/pool/main/o/openal-soft/libopenal1_1.24.2-1";

/// Name the library is stored under, whatever the package calls it
/// (`libopenal.so.1 -> libopenal.so.1.24.2` inside the `.deb`).
const LINUX_LIBRARY: &str = "libopenal.so.1";
const WINDOWS_LIBRARY: &str = "soft_oal.dll";

/// ureq caps a body at 10 MiB by default; the Windows zip is larger.
const MAX_BODY: u64 = 64 * 1024 * 1024;

/// Make an OpenAL library available to [`openal::OpenAl::open`]. Returns the library
/// that was installed into the asset root; `None` means the system's own
/// OpenAL was found (or this platform needs no install), so nothing changed.
pub fn ensure(root: &Path) -> Option<PathBuf> {
    // A system copy comes first: a distribution package stays the one in
    // use, and this path never touches the network.
    if openal::available() {
        return None;
    }
    if !cfg!(any(windows, target_os = "linux")) {
        // macOS always ships `OpenAL.framework`; there is no package to add.
        return None;
    }
    let target = root.join("openal").join(if cfg!(windows) {
        WINDOWS_LIBRARY
    } else {
        LINUX_LIBRARY
    });
    // Installed by an earlier start (or copied in by hand): use it as is.
    if openal::loads(&target) {
        return Some(target);
    }
    println!("[sound] no OpenAL found; installing OpenAL Soft");
    let result = if cfg!(windows) {
        let dir = root.join("openal");
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("{}: {err}", dir.display()))
            .and_then(|()| fetch(WINDOWS_ZIP))
            .and_then(|bytes| extract_dll(&bytes))
            .and_then(|dll| {
                std::fs::write(&target, dll).map_err(|err| format!("{}: {err}", target.display()))
            })
    } else {
        let dir = root.join("openal");
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("{}: {err}", dir.display()))
            .and_then(|()| fetch(&linux_deb_url()))
            .and_then(|bytes| extract_deb(&bytes, &dir).map(|_| ()))
    };
    match result {
        Ok(()) if openal::loads(&target) => {
            println!("[sound] installed {}", target.display());
            Some(target)
        }
        Ok(()) => {
            eprintln!(
                "[sound] {}: the installed library does not load",
                target.display()
            );
            None
        }
        Err(err) => {
            eprintln!("[sound] OpenAL Soft could not be installed: {err}");
            None
        }
    }
}

/// Keep OpenAL Soft off PipeWire when no PipeWire server is running.
///
/// Distributions install PipeWire's client library without the daemon on
/// plenty of systems (Arch's `libpipewire`, or a removed `pipewire` package).
/// OpenAL Soft's PipeWire driver then cannot read `client.conf` and prints a
/// wall of `[W][pw.conf]`/`[ALSOFT]` lines on every device open before falling
/// back to ALSA. With no `pipewire-0` socket in the session this writes a
/// minimal `alsoft.conf` next to the installed library and points
/// `ALSOFT_CONF` at it, so OpenAL goes to PulseAudio (`pipewire-pulse` or a
/// plain PulseAudio server) and then ALSA without the doomed PipeWire attempt.
/// A running PipeWire server, and a user's own `ALSOFT_CONF`, are left alone.
#[cfg(target_os = "linux")]
pub fn use_alsa_without_pipewire(root: &Path) {
    if std::env::var_os("ALSOFT_CONF").is_some() || pipewire_running() {
        return;
    }
    let dir = root.join("openal");
    let conf = dir.join("alsoft.conf");
    if std::fs::create_dir_all(&dir).is_err()
        || std::fs::write(&conf, "[general]\ndrivers = pulse,alsa\n").is_err()
    {
        return;
    }
    // SAFETY: callers run this from `main` before the window, the mixer thread
    // or any library load exists, so no other thread is touching the
    // environment.
    unsafe { std::env::set_var("ALSOFT_CONF", &conf) };
}

#[cfg(not(target_os = "linux"))]
pub fn use_alsa_without_pipewire(_root: &Path) {}

/// Whether the session's PipeWire daemon is reachable (its socket lives in
/// `$XDG_RUNTIME_DIR`).
#[cfg(target_os = "linux")]
fn pipewire_running() -> bool {
    let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") else {
        return false;
    };
    std::path::Path::new(&runtime).join("pipewire-0").exists()
}

/// The `libopenal1` package for this machine's architecture.
fn linux_deb_url() -> String {
    let arch = if cfg!(target_arch = "x86_64") {
        "amd64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "i386"
    } else {
        // armv6 and armv7 share one build.
        "armhf"
    };
    format!("{LINUX_DEB}_{arch}.deb")
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|err| format!("{url}: {err}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|err| format!("{url}: {err}"))
}

/// `soft_oal.dll` for this machine's architecture, out of the official zip:
/// the release keeps one DLL per architecture under `bin/Win32|Win64`.
fn extract_dll(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|err| format!("{WINDOWS_ZIP}: {err}"))?;
    let arch = if cfg!(target_arch = "x86") {
        "win32"
    } else {
        "win64"
    };
    let needle = format!("/bin/{arch}/{WINDOWS_LIBRARY}");
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|err| err.to_string())?;
        if file.is_dir() || !file.name().to_ascii_lowercase().ends_with(&needle) {
            continue;
        }
        let mut dll = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut dll).map_err(|err| err.to_string())?;
        return Ok(dll);
    }
    Err(format!("{WINDOWS_LIBRARY} is not in the archive"))
}

/// Copy the package's `libopenal.so.1` into `dir`, unpacked without root.
fn extract_deb(bytes: &[u8], dir: &Path) -> Result<PathBuf, String> {
    let work = dir.join("deb");
    // A half-finished extraction from a killed first launch is replaced.
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|err| format!("{}: {err}", work.display()))?;
    let archive = work.join("libopenal1.deb");
    std::fs::write(&archive, bytes).map_err(|err| format!("{}: {err}", archive.display()))?;
    let unpacked = unpack(&archive, &work).and_then(|()| {
        let library =
            find_library(&work).ok_or_else(|| "the package holds no libopenal.so.1".to_owned())?;
        let installed = dir.join(LINUX_LIBRARY);
        std::fs::copy(&library, &installed)
            .map_err(|err| format!("{}: {err}", installed.display()))?;
        Ok(installed)
    });
    let _ = std::fs::remove_dir_all(&work);
    unpacked
}

/// Unpack the `.deb`'s payload into `work`, with whichever archiver the
/// machine has.
fn unpack(archive: &Path, work: &Path) -> Result<(), String> {
    // `dpkg-deb -x` unpacks a whole package in one step: the `ar` container
    // and the `data.tar.xz` inside it, as Debian and Ubuntu ship it.
    let _ = Command::new("dpkg-deb")
        .arg("-x")
        .arg(archive)
        .arg(work)
        .status();
    if find_library(work).is_none() {
        let data = work.join("data.tar.xz");
        // `bsdtar` (libarchive) opens the container itself; GNU `ar` is the
        // last resort, and writes into its working directory.
        if !data.is_file() {
            let _ = Command::new("bsdtar")
                .arg("-xf")
                .arg(archive)
                .arg("-C")
                .arg(work)
                .status();
        }
        if !data.is_file() {
            let _ = Command::new("ar")
                .arg("x")
                .arg(archive)
                .current_dir(work)
                .status();
        }
        if !data.is_file() {
            return Err("no archiver could open the package".to_owned());
        }
        let payload = work.join("data");
        std::fs::create_dir_all(&payload)
            .map_err(|err| format!("{}: {err}", payload.display()))?;
        // Both `tar` and `bsdtar` detect the payload's `xz` compression.
        for tool in ["tar", "bsdtar"] {
            let _ = Command::new(tool)
                .arg("-xf")
                .arg(&data)
                .arg("-C")
                .arg(&payload)
                .status();
            if find_library(work).is_some() {
                break;
            }
        }
    }
    if find_library(work).is_none() {
        return Err("the package holds no libopenal.so.1".to_owned());
    }
    Ok(())
}

/// Largest regular file named `libopenal.so.1*`: the versioned library
/// itself, next to the package's `libopenal.so.1` symlink.
fn find_library(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                stack.push(path);
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with(LINUX_LIBRARY) || !metadata.is_file() {
                continue;
            }
            if best.as_ref().is_none_or(|(size, _)| metadata.len() > *size) {
                best = Some((metadata.len(), path));
            }
        }
    }
    best.map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::{ensure, find_library, linux_deb_url, openal};

    /// Downloads OpenAL Soft and opens it. Ignored by default: the suite
    /// stays offline, and a machine with a system copy installs nothing.
    #[test]
    #[ignore = "downloads OpenAL Soft from the network"]
    fn a_missing_openal_is_installed_and_opens() {
        use crate::audio::{Backend, Engine};

        let root = std::env::temp_dir().join("mcrender-openal-install");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        if openal::available() {
            // A system copy wins: this path is the one the install exists
            // for, so there is nothing to check here.
            return;
        }
        let library = ensure(&root).expect("OpenAL Soft is installed");
        assert!(library.is_file());
        assert!(library.starts_with(&root));
        openal::set_local_library(library);
        let engine = Engine::new(Backend::OpenAl, "");
        eprintln!("device: {}", engine.device());
        assert!(engine.device().starts_with("OpenAL"), "{}", engine.device());
        assert!(!engine.devices().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_package_url_matches_the_architecture() {
        let url = linux_deb_url();
        let arch = if cfg!(target_arch = "x86_64") {
            "amd64"
        } else if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "armhf"
        };
        assert!(url.ends_with(&format!("_{arch}.deb")), "{url}");
        assert_eq!(url.matches("libopenal1").count(), 1);
    }

    #[test]
    fn the_versioned_library_wins_over_its_symlink() {
        // The package ships `libopenal.so.1 -> libopenal.so.1.24.2`, and the
        // symlink is not a regular file: the payload itself must be picked.
        let dir = std::env::temp_dir().join("mcrender-openal-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("usr/lib/aarch64-linux-gnu")).unwrap();
        let target = dir.join("usr/lib/aarch64-linux-gnu/libopenal.so.1.24.2");
        std::fs::write(&target, b"library").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("libopenal.so.1.24.2", dir.join("usr/lib/aarch64-linux-gnu/libopenal.so.1"))
            .unwrap();
        assert_eq!(find_library(&dir), Some(target));
        // Nothing to find is not an error, just no library.
        let empty = std::env::temp_dir().join("mcrender-openal-test-empty");
        let _ = std::fs::remove_dir_all(&empty);
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(find_library(&empty), None);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }
}
