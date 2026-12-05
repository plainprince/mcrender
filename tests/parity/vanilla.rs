//! Boot vanilla Minecraft and drive it through X11.
//!
//! The game is launched with the same arguments a launcher would use, its
//! window is found by `_NET_WM_PID` (never by title: a launcher instance on
//! the same desktop can have the same title, and typed keys must only reach
//! our process), and screenshots are taken with the game's own F2 key so the
//! captured image is exactly the game's framebuffer.

#![allow(dead_code)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::fetch::Runtime;
use crate::x11::{X11, KEY_ESCAPE, KEY_F2};

pub type Result<T> = std::result::Result<T, String>;

const VANILLA_OPTIONS: &str = "\
guiScale:{scale}
maxFps:60
enableVsync:false
narrator:0
menuBackgroundBlurriness:0
panoramaScrollSpeed:0.0
hideSplashTexts:false
onboardAccessibility:false
skipMultiplayerWarning:true
joinedFirstServer:true
pauseOnLostFocus:false
fullscreen:false
exclusiveFullscreen:false
soundCategory_master:0.0
soundCategory_music:0.0
renderDistance:2
simulationDistance:5
lang:en_us
tutorialStep:none
darkMojangStudiosBackground:false
";

pub struct Vanilla {
    child: Child,
    pub x11: X11,
    pub window: u64,
    pub game_dir: PathBuf,
    pub log_path: PathBuf,
    pub screenshots: PathBuf,
    pub scale: u32,
}

fn classpath(runtime: &Runtime) -> String {
    runtime
        .classpath
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

impl Vanilla {
    /// Start the game and wait for its window. `wait_ready` then waits for the
    /// title screen.
    pub fn launch(
        work: &Path,
        runtime: &Runtime,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Result<Self> {
        let game_dir = work.join("vanilla-gamedir");
        if game_dir.exists() {
            fs::remove_dir_all(&game_dir)
                .map_err(|err| format!("{}: {err}", game_dir.display()))?;
        }
        let screenshots = game_dir.join("screenshots");
        fs::create_dir_all(&screenshots)
            .map_err(|err| format!("{}: {err}", screenshots.display()))?;
        fs::write(
            game_dir.join("options.txt"),
            VANILLA_OPTIONS.replace("{scale}", &scale.to_string()),
        )
        .map_err(|err| format!("{}: {err}", game_dir.display()))?;

        let log_path = game_dir.join("parity-launcher.log");
        let log = File::create(&log_path).map_err(|err| format!("{}: {err}", log_path.display()))?;
        let natives = runtime.natives.display().to_string();
        let mut command = Command::new("java");
        command
            .arg("-Xmx3G")
            .arg("--enable-native-access=ALL-UNNAMED")
            .arg("-Dfile.encoding=UTF-8")
            .arg(format!("-Djava.library.path={natives}"))
            .arg(format!("-Dorg.lwjgl.librarypath={natives}"))
            .arg("-cp")
            .arg(classpath(runtime))
            .arg(&runtime.main_class)
            .arg("--username")
            .arg("Parity")
            .arg("--version")
            .arg(&runtime.version)
            .arg("--gameDir")
            .arg(&game_dir)
            .arg("--assetsDir")
            .arg(&runtime.assets_dir)
            .arg("--assetIndex")
            .arg(&runtime.asset_index)
            .arg("--uuid")
            .arg("0")
            .arg("--accessToken")
            .arg("0")
            .arg("--versionType")
            .arg("release")
            .arg("--width")
            .arg(width.to_string())
            .arg("--height")
            .arg(height.to_string())
            .current_dir(&game_dir)
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(
                File::options()
                    .append(true)
                    .open(&log_path)
                    .map_err(|err| format!("{}: {err}", log_path.display()))?,
            ));
        // SDL 3 would otherwise pick Wayland; the harness talks X11 so it can
        // find the window, size it and inject keys.
        command
            .env("SDL_VIDEODRIVER", "x11")
            .env("SDL_VIDEO_DRIVER", "x11")
            .env("LIBGL_ALWAYS_SOFTWARE", "1");

        let child = command
            .spawn()
            .map_err(|err| format!("cannot start java: {err}"))?;
        let pid = child.id();
        let x11 = X11::open()?;
        let window = {
            let deadline = Instant::now() + Duration::from_secs(300);
            loop {
                if let Some(window) = x11.find_pid(pid) {
                    break window;
                }
                if Instant::now() > deadline {
                    let tail = fs::read_to_string(&log_path).unwrap_or_default();
                    return Err(format!(
                        "vanilla window never appeared (no window with _NET_WM_PID {pid}).\n\
                         DISPLAY={:?}\nLast log lines:\n{}",
                        std::env::var("DISPLAY").unwrap_or_default(),
                        tail.chars().rev().take(3000).collect::<String>().chars().rev().collect::<String>()
                    ));
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        };
        x11.focus(window);
        Ok(Self {
            child,
            x11,
            window,
            game_dir,
            log_path,
            screenshots,
            scale,
        })
    }

    /// Wait until the game reached the title screen (the first atlas pass is
    /// logged right before it) and let the panorama fade in.
    pub fn wait_ready(&self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let log = fs::read_to_string(&self.log_path).unwrap_or_default();
            if log.contains("Sound engine started") && log.contains("Created:") {
                std::thread::sleep(Duration::from_secs(5));
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "vanilla did not reach the title screen within {:?}\nLast log lines:\n{}",
                    timeout,
                    tail(&log, 3000)
                ));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    pub fn size(&self) -> Result<(u32, u32)> {
        let (_, _, width, height) = self.x11.geometry(self.window)?;
        Ok((width, height))
    }

    /// Move the pointer to a GUI-space position.
    pub fn move_to(&self, x: f64, y: f64) -> Result<()> {
        self.x11
            .move_in_window(self.window, (x * self.scale as f64) as i32, (y * self.scale as f64) as i32)
    }

    pub fn click(&self, x: f64, y: f64) -> Result<()> {
        self.x11.focus(self.window);
        self.x11
            .click_in_window(self.window, (x * self.scale as f64) as i32, (y * self.scale as f64) as i32)
    }

    pub fn press_escape(&self) {
        self.x11.focus(self.window);
        self.x11.key(KEY_ESCAPE);
    }

    fn screenshot_names(&self) -> Vec<String> {
        fs::read_dir(&self.screenshots)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Press F2 and copy the PNG the game writes to `out`.
    pub fn screenshot(&self, out: &Path) -> Result<()> {
        let before = self.screenshot_names();
        self.x11.focus(self.window);
        self.x11.key(KEY_F2);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut shot = None;
        while Instant::now() < deadline {
            if let Ok(entries) = fs::read_dir(&self.screenshots) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.ends_with(".png") && !before.contains(&name) {
                        shot = Some(entry.path());
                        break;
                    }
                }
            }
            if shot.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let shot = shot.ok_or_else(|| {
            format!(
                "Minecraft did not write a screenshot after F2.\nLast log lines:\n{}",
                tail(&fs::read_to_string(&self.log_path).unwrap_or_default(), 2000)
            )
        })?;
        // The game writes asynchronously; wait until the size settles.
        let mut last = 0;
        for _ in 0..50 {
            let size = shot.metadata().map(|m| m.len()).unwrap_or(0);
            if size == last && size > 0 {
                break;
            }
            last = size;
            std::thread::sleep(Duration::from_millis(150));
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        fs::copy(&shot, out).map_err(|err| format!("{}: {err}", shot.display()))?;
        Ok(())
    }

    pub fn tail_log(&self, chars: usize) -> String {
        tail(&fs::read_to_string(&self.log_path).unwrap_or_default(), chars)
    }
}

fn tail(text: &str, chars: usize) -> String {
    let mut tail: String = text.chars().rev().take(chars).collect();
    tail = tail.chars().rev().collect();
    tail
}

impl Drop for Vanilla {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// `game_dir` is kept for diagnostics (the harness writes reports next to the
// captures, not the game files).
impl std::fmt::Debug for Vanilla {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Vanilla")
            .field("window", &self.window)
            .field("game_dir", &self.game_dir)
            .finish()
    }
}
