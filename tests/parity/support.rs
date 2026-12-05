//! PNG I/O, mask expressions and the per-region pixel comparison used by the
//! parity test, plus the mcrender side of a capture.

#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

pub type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

pub struct Png {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB, 3 bytes per pixel.
    pub rgb: Vec<u8>,
}

pub fn load_png(path: &Path) -> Result<Png> {
    let bytes = fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let rgb = image.to_rgb8();
    let (width, height) = rgb.dimensions();
    Ok(Png {
        width,
        height,
        rgb: rgb.into_raw(),
    })
}

/// Vanilla's resource reload covers the game with a flat red Mojang splash.
/// After the Resource Packs page closes, 26.3 reloads resources and swallows
/// every click until it finishes, so the harness has to wait for that field to
/// go away instead of clicking into the void.
pub fn is_loading_overlay(image: &Png) -> bool {
    let step_x = (image.width as usize / 32).max(8);
    let step_y = (image.height as usize / 32).max(8);
    let mut red = 0;
    let mut samples = 0;
    for y in (0..image.height as usize).step_by(step_y) {
        for x in (0..image.width as usize).step_by(step_x) {
            let i = (y * image.width as usize + x) * 3;
            let (r, g, b) = (image.rgb[i], image.rgb[i + 1], image.rgb[i + 2]);
            samples += 1;
            if r > 120 && g < 80 && b < 80 {
                red += 1;
            }
        }
    }
    samples > 0 && red * 100 >= samples * 95
}

pub fn save_png(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let image = image::RgbImage::from_raw(width, height, rgb.to_vec())
        .ok_or_else(|| "image buffer size does not match its dimensions".to_owned())?;
    image
        .save(path)
        .map_err(|err| format!("{}: {err}", path.display()))
}

// ---------------------------------------------------------------------------
// GUI-pixel expressions ("w/2-51", "h/4+154", ...)
// ---------------------------------------------------------------------------

pub fn eval_expr(expr: &str, width: i32, height: i32) -> Result<i32> {
    let mut parser = ExprParser {
        bytes: expr.as_bytes(),
        pos: 0,
        width,
        height,
    };
    let value = parser.expression()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("unexpected trailing characters in `{expr}`"));
    }
    Ok(value)
}

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    width: i32,
    height: i32,
}

impl ExprParser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expression(&mut self) -> Result<i32> {
        let mut value = self.term()?;
        while let Some(byte) = self.peek() {
            match byte {
                b'+' => {
                    self.pos += 1;
                    value = value.wrapping_add(self.term()?);
                }
                b'-' => {
                    self.pos += 1;
                    value = value.wrapping_sub(self.term()?);
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<i32> {
        let mut value = self.unary()?;
        while let Some(byte) = self.peek() {
            match byte {
                b'*' => {
                    self.pos += 1;
                    value = value.wrapping_mul(self.unary()?);
                }
                b'/' => {
                    self.pos += 1;
                    let divisor = self.unary()?;
                    if divisor == 0 {
                        return Err("division by zero in a mask expression".to_owned());
                    }
                    value /= divisor;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<i32> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
            return Ok(-self.unary()?);
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<i32> {
        let Some(byte) = self.peek() else {
            return Err("unexpected end of expression".to_owned());
        };
        if byte == b'(' {
            self.pos += 1;
            let value = self.expression()?;
            if self.peek() != Some(b')') {
                return Err("missing `)` in a mask expression".to_owned());
            }
            self.pos += 1;
            return Ok(value);
        }
        if byte == b'w' || byte == b'h' {
            self.pos += 1;
            return Ok(if byte == b'w' { self.width } else { self.height });
        }
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(format!(
                "unexpected `{}` in a mask expression",
                byte as char
            ));
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("0");
        text.parse()
            .map_err(|_| format!("invalid number `{text}` in a mask expression"))
    }
}

pub fn scalar(value: &Value, width: i32, height: i32) -> Result<i32> {
    match value {
        Value::Number(number) => Ok(number.as_i64().unwrap_or(0) as i32),
        Value::String(expression) => eval_expr(expression, width, height),
        other => Err(format!("expected a number or expression, got {other}")),
    }
}

// ---------------------------------------------------------------------------
// Masks
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub struct Mask {
    pub name: String,
    pub why: String,
    pub rect: Rect,
}

pub struct MaskSet {
    pub bad_delta: u8,
    pub max_mean: Option<f64>,
    pub max_bad_pct: Option<f64>,
    pub max_worst: Option<f64>,
    pub ignore: Vec<Mask>,
    pub regions: Vec<Mask>,
}

fn parse_masks(value: &Value, width: i32, height: i32, scale: i32) -> Result<Vec<Mask>> {
    let mut masks = Vec::new();
    let Some(list) = value.as_array() else {
        return Ok(masks);
    };
    for entry in list {
        let name = entry["name"].as_str().unwrap_or("unnamed").to_owned();
        let why = entry["why"].as_str().unwrap_or("").to_owned();
        let rect = entry["rect"]
            .as_array()
            .ok_or_else(|| format!("mask `{name}` has no rect"))?;
        if rect.len() != 4 {
            return Err(format!("mask `{name}` needs four rect values"));
        }
        masks.push(Mask {
            name,
            why,
            rect: Rect {
                x: scalar(&rect[0], width, height)? * scale,
                y: scalar(&rect[1], width, height)? * scale,
                w: scalar(&rect[2], width, height)? * scale,
                h: scalar(&rect[3], width, height)? * scale,
            },
        });
    }
    Ok(masks)
}

/// Read one mask section (`title` or `screen`) from `regions.json` and scale
/// its GUI-pixel rects to the capture.
pub fn load_mask_set(
    path: &Path,
    section: &str,
    width: u32,
    height: u32,
    scale: u32,
) -> Result<MaskSet> {
    let bytes = fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let config: Value = serde_json::from_slice(&bytes)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let group = config
        .get(section)
        .ok_or_else(|| format!("{} has no `{section}` section", path.display()))?;
    let gui_width = (width / scale.max(1)) as i32;
    let gui_height = (height / scale.max(1)) as i32;
    Ok(MaskSet {
        bad_delta: group["bad_pixel_delta"].as_u64().unwrap_or(32) as u8,
        max_mean: group["max_mean_abs"].as_f64(),
        max_bad_pct: group["max_bad_pct"].as_f64(),
        max_worst: group["max_worst_region"].as_f64(),
        ignore: parse_masks(
            group.get("ignore").unwrap_or(&Value::Null),
            gui_width,
            gui_height,
            scale as i32,
        )?,
        regions: parse_masks(
            group.get("regions").unwrap_or(&Value::Null),
            gui_width,
            gui_height,
            scale as i32,
        )?,
    })
}

// ---------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub struct Stat {
    pub pixels: u64,
    pub mean: f64,
    pub bad_pct: f64,
    pub peak: u8,
}

pub struct Region {
    pub name: String,
    pub why: String,
    pub stat: Stat,
}

pub struct Comparison {
    pub masked: Stat,
    pub whole: Stat,
    pub regions: Vec<Region>,
    pub worst: Option<String>,
    pub failures: Vec<String>,
}

fn clip(rect: Rect, width: i32, height: i32) -> Rect {
    let x = rect.x.max(0).min(width);
    let y = rect.y.max(0).min(height);
    let right = (rect.x + rect.w).max(0).min(width);
    let bottom = (rect.y + rect.h).max(0).min(height);
    Rect {
        x,
        y,
        w: (right - x).max(0),
        h: (bottom - y).max(0),
    }
}

fn stats(
    vanilla: &Png,
    ours: &Png,
    masked: &[bool],
    rect: Rect,
    respect_masks: bool,
    bad_delta: u8,
) -> Stat {
    let rect = clip(rect, vanilla.width as i32, vanilla.height as i32);
    let mut total = 0u64;
    let mut bad = 0u64;
    let mut sum = 0u64;
    let mut peak = 0u8;
    for y in rect.y..rect.y + rect.h {
        let row = (y as u32 * vanilla.width) as usize;
        for x in rect.x..rect.x + rect.w {
            let index = row + x as usize;
            if respect_masks && masked.get(index).copied().unwrap_or(false) {
                continue;
            }
            let pixel = index * 3;
            let delta = (0..3)
                .map(|channel| {
                    vanilla.rgb[pixel + channel].abs_diff(ours.rgb[pixel + channel])
                })
                .max()
                .unwrap_or(0);
            sum += delta as u64;
            total += 1;
            if delta > bad_delta {
                bad += 1;
            }
            peak = peak.max(delta);
        }
    }
    Stat {
        pixels: total,
        mean: if total == 0 { 0.0 } else { sum as f64 / total as f64 },
        bad_pct: if total == 0 { 0.0 } else { 100.0 * bad as f64 / total as f64 },
        peak,
    }
}

pub fn compare(vanilla: &Png, ours: &Png, masks: &MaskSet) -> Result<Comparison> {
    if (vanilla.width, vanilla.height) != (ours.width, ours.height) {
        return Err(format!(
            "size mismatch: vanilla {}x{}, mcrender {}x{}",
            vanilla.width, vanilla.height, ours.width, ours.height
        ));
    }
    let width = vanilla.width as i32;
    let height = vanilla.height as i32;
    let mut masked = vec![false; (width * height) as usize];
    for mask in &masks.ignore {
        let rect = clip(mask.rect, width, height);
        for y in rect.y..rect.y + rect.h {
            let row = (y as u32 * vanilla.width) as usize;
            for x in rect.x..rect.x + rect.w {
                masked[row + x as usize] = true;
            }
        }
    }

    let whole = stats(
        vanilla,
        ours,
        &masked,
        Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        },
        false,
        masks.bad_delta,
    );
    let overall = stats(
        vanilla,
        ours,
        &masked,
        Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        },
        true,
        masks.bad_delta,
    );

    // Regions respect the ignore masks too: the splash is drawn across the
    // logo and badge, and comparing its random text there would drown out the
    // texture differences those regions exist to catch.
    let mut regions = Vec::new();
    for mask in &masks.regions {
        regions.push(Region {
            name: mask.name.clone(),
            why: mask.why.clone(),
            stat: stats(vanilla, ours, &masked, mask.rect, true, masks.bad_delta),
        });
    }

    let worst = regions
        .iter()
        .max_by(|a, b| a.stat.mean.total_cmp(&b.stat.mean))
        .map(|region| region.name.clone());

    let mut failures = Vec::new();
    if let Some(limit) = masks.max_mean {
        if overall.mean > limit {
            failures.push(format!("mean abs difference {:.2} > {limit}", overall.mean));
        }
    }
    if let Some(limit) = masks.max_bad_pct {
        if overall.bad_pct > limit {
            failures.push(format!("bad pixels {:.2}% > {limit}%", overall.bad_pct));
        }
    }
    if let (Some(limit), Some(worst)) = (
        masks.max_worst,
        regions
            .iter()
            .max_by(|a, b| a.stat.mean.total_cmp(&b.stat.mean)),
    ) {
        if worst.stat.mean > limit {
            failures.push(format!(
                "worst region `{}` mean {:.2} > {limit}",
                worst.name, worst.stat.mean
            ));
        }
    }

    Ok(Comparison {
        masked: overall,
        whole,
        regions,
        worst,
        failures,
    })
}

/// Amplified difference heat map, with masked pixels dimmed.
pub fn write_diff(path: &Path, vanilla: &Png, ours: &Png, masks: &MaskSet) -> Result<()> {
    let width = vanilla.width as i32;
    let height = vanilla.height as i32;
    let mut masked = vec![false; (width * height) as usize];
    for mask in &masks.ignore {
        let rect = clip(mask.rect, width, height);
        for y in rect.y..rect.y + rect.h {
            let row = (y as u32 * vanilla.width) as usize;
            for x in rect.x..rect.x + rect.w {
                masked[row + x as usize] = true;
            }
        }
    }
    let mut heat = vec![0u8; (width * height * 3) as usize];
    for y in 0..height {
        let row = (y as u32 * vanilla.width) as usize;
        for x in 0..width {
            let index = row + x as usize;
            let pixel = index * 3;
            if masked[index] {
                heat[pixel] = 32;
                heat[pixel + 1] = 24;
                heat[pixel + 2] = 32;
                continue;
            }
            let delta = (0..3)
                .map(|channel| vanilla.rgb[pixel + channel].abs_diff(ours.rgb[pixel + channel]))
                .max()
                .unwrap_or(0);
            let value = delta.saturating_mul(6);
            heat[pixel] = value;
            heat[pixel + 1] = value / 3;
        }
    }
    save_png(path, vanilla.width, vanilla.height, &heat)
}

// ---------------------------------------------------------------------------
// mcrender side
// ---------------------------------------------------------------------------

const MCRENDER_OPTIONS: &str = "\
guiScale:{scale}
maxFps:260
enableVsync:false
fov:70
panoramaSet:{panorama}
panoramaSpeed:0.00
menuBlur:0
chatDelay:0.0
notificationDisplayTime:1.0
debug:false
skipMultiplayerWarning:true
soundCategory_master:0.00
soundCategory_music:0.00
lang:en_us
resourcePacks:[\"vanilla\"]
graphicsBackend:software
";

pub struct RenderRequest {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub screen: Option<String>,
    pub cursor: Option<(i32, i32)>,
    pub panorama: String,
}

/// Render one mcrender frame headlessly at an exact size.
pub fn render_mcrender(
    work: &Path,
    repo_root: &Path,
    request: &RenderRequest,
    out: &Path,
) -> Result<()> {
    let root = work.join("mcrender-root");
    fs::create_dir_all(&root).map_err(|err| format!("{}: {err}", root.display()))?;
    let assets = root.join("assets");
    if !assets.exists() {
        let source = repo_root.join("assets");
        if source.is_dir() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&source, &assets)
                .map_err(|err| format!("{}: {err}", assets.display()))?;
            #[cfg(not(unix))]
            fs::create_dir_all(&assets).map_err(|err| format!("{}: {err}", assets.display()))?;
        } else {
            // No downloaded assets yet: give mcrender a real directory and it
            // fetches the vanilla set itself on this first capture.
            fs::create_dir_all(&assets).map_err(|err| format!("{}: {err}", assets.display()))?;
        }
    }
    let accounts = repo_root.join("mcrender-accounts.dat");
    if accounts.is_file() && !root.join("mcrender-accounts.dat").is_file() {
        let _ = fs::copy(accounts, root.join("mcrender-accounts.dat"));
    }
    fs::write(
        root.join("options.txt"),
        MCRENDER_OPTIONS
            .replace("{scale}", &request.scale.to_string())
            .replace("{panorama}", &request.panorama),
    )
    .map_err(|err| format!("{}: {err}", root.display()))?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }

    let mut command = Command::new(env!("CARGO_BIN_EXE_mcrender"));
    command
        .arg("--screenshot")
        .arg(out)
        .arg("--width")
        .arg(request.width.to_string())
        .arg("--height")
        .arg(request.height.to_string())
        .arg("--scale")
        .arg(request.scale.to_string())
        .arg("--time")
        .arg("0")
        .arg("--splash")
        .arg("0")
        .arg("--backend")
        .arg("software")
        .arg("--assets")
        .arg(&root)
        .arg("--sound")
        .arg("null");
    if let Some(screen) = &request.screen {
        command.arg("--screen").arg(screen);
    }
    if let Some((x, y)) = request.cursor {
        command.arg("--cursor").arg(format!("{x},{y}"));
    }
    let output = command
        .output()
        .map_err(|err| format!("cannot run mcrender: {err}"))?;
    if !output.status.success() || !out.is_file() {
        return Err(format!(
            "mcrender capture failed ({}):\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}
