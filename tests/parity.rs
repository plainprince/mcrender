//! Pixel-parity harness: boot vanilla Minecraft and this renderer, drive the
//! same UI steps on both sides, capture each screen and compare.
//!
//! ```text
//! cargo test --release --test parity -- --ignored --nocapture
//! ```
//!
//! `PARITY_VERSION` overrides the vanilla release (default 26.3) and
//! `PARITY_WORK` the working directory (default `<repo>/parity`, gitignored).

#[path = "parity/fetch.rs"]
mod fetch;
#[path = "parity/support.rs"]
mod support;
#[path = "parity/vanilla.rs"]
mod vanilla;
#[path = "parity/x11.rs"]
mod x11;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use support::RenderRequest;
use vanilla::Vanilla;

type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// Scenario file
// ---------------------------------------------------------------------------

struct Scenario {
    name: String,
    /// Mask section in `regions.json`.
    masks: String,
    /// Whether the thresholds in that section gate the run.
    strict: bool,
    why: Option<String>,
    steps: Vec<Step>,
    screen: Option<String>,
    cursor: Option<(Value, Value)>,
    /// Only check that mcrender draws this screen; vanilla is not compared.
    render_only: bool,
}

enum Step {
    Click(Value, Value),
    Move(Value, Value),
    Key(String),
    Wait(u64),
}

struct Config {
    width: u32,
    height: u32,
    scale: u32,
    panorama: String,
    scenarios: Vec<Scenario>,
}

fn load_config(path: &Path) -> Result<Config> {
    let text = fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let json: Value =
        serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let scenarios = json["scenarios"]
        .as_array()
        .ok_or_else(|| format!("{} has no `scenarios` list", path.display()))?
        .iter()
        .map(parse_scenario)
        .collect::<Result<Vec<_>>>()?;
    Ok(Config {
        width: json["width"].as_u64().unwrap_or(854) as u32,
        height: json["height"].as_u64().unwrap_or(480) as u32,
        scale: json["scale"].as_u64().unwrap_or(2) as u32,
        panorama: json["panorama"].as_str().unwrap_or("26.3").to_owned(),
        scenarios,
    })
}

fn parse_scenario(value: &Value) -> Result<Scenario> {
    let name = value["name"]
        .as_str()
        .ok_or("a scenario has no name")?
        .to_owned();
    let mut steps = Vec::new();
    for step in value["steps"].as_array().into_iter().flatten() {
        if let Some(pair) = step.get("click") {
            let (x, y) = parse_pair(pair)?;
            steps.push(Step::Click(x, y));
        } else if let Some(pair) = step.get("move") {
            let (x, y) = parse_pair(pair)?;
            steps.push(Step::Move(x, y));
        } else if let Some(key) = step.get("key").and_then(Value::as_str) {
            steps.push(Step::Key(key.to_owned()));
        } else if let Some(wait) = step.get("wait").and_then(Value::as_u64) {
            steps.push(Step::Wait(wait));
        } else {
            return Err(format!("scenario `{name}` has an unknown step: {step}"));
        }
    }
    Ok(Scenario {
        name,
        masks: value["masks"].as_str().unwrap_or("screen").to_owned(),
        strict: value["strict"].as_bool().unwrap_or(false),
        why: value["why"].as_str().map(str::to_owned),
        steps,
        screen: value["mcrender"]["screen"].as_str().map(str::to_owned),
        cursor: value["mcrender"]["cursor"].as_array().and_then(|cursor| {
            (cursor.len() == 2).then(|| (cursor[0].clone(), cursor[1].clone()))
        }),
        render_only: value["render_only"].as_bool().unwrap_or(false),
    })
}

fn parse_pair(value: &Value) -> Result<(Value, Value)> {
    let pair = value
        .as_array()
        .ok_or_else(|| format!("expected [x, y], got {value}"))?;
    if pair.len() != 2 {
        return Err(format!("expected [x, y], got {value}"));
    }
    Ok((pair[0].clone(), pair[1].clone()))
}

// ---------------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------------

fn gui_point(value: &Value, gui_width: i32, gui_height: i32) -> Result<f64> {
    support::scalar(value, gui_width, gui_height).map(f64::from)
}

fn apply(vanilla: &Vanilla, step: &Step, gui_width: i32, gui_height: i32) -> Result<()> {
    match step {
        Step::Click(x, y) => {
            vanilla.click(
                gui_point(x, gui_width, gui_height)?,
                gui_point(y, gui_width, gui_height)?,
            )?;
            std::thread::sleep(Duration::from_millis(800));
        }
        Step::Move(x, y) => {
            vanilla.move_to(
                gui_point(x, gui_width, gui_height)?,
                gui_point(y, gui_width, gui_height)?,
            )?;
            std::thread::sleep(Duration::from_millis(300));
        }
        Step::Key(key) => {
            let keysym = match key.to_ascii_lowercase().as_str() {
                "escape" | "esc" => x11::KEY_ESCAPE,
                "f2" => x11::KEY_F2,
                other => return Err(format!("unknown key `{other}` in a scenario")),
            };
            vanilla.x11.focus(vanilla.window);
            vanilla.x11.key(keysym);
            std::thread::sleep(Duration::from_millis(400));
        }
        Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
    }
    Ok(())
}

/// Closing the Resource Packs page makes 26.3 reload resources, and the red
/// Mojang splash it shows swallows input. Probe with F2 until the field is
/// gone, so the next scenario's clicks land instead of disappearing.
fn wait_for_menu(vanilla: &Vanilla) -> Result<()> {
    let probe = std::env::temp_dir().join("parity-probe.png");
    for _ in 0..60 {
        vanilla.screenshot(&probe)?;
        if !support::is_loading_overlay(&support::load_png(&probe)?) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("vanilla stayed on the resource-reload splash for 30 s".to_owned())
}

fn reset_to_title(vanilla: &Vanilla) -> Result<()> {
    // Screens nest at most three deep (title -> options -> subpage), so three
    // escapes always land back on the title.
    for _ in 0..3 {
        vanilla.press_escape();
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(400));
    wait_for_menu(vanilla)?;
    // The reload also swallowed those escapes: whatever page was open when it
    // started is still open, so walk back to the title again.
    for _ in 0..3 {
        vanilla.press_escape();
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(400));
    Ok(())
}

fn run() -> Result<()> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let work = std::env::var_os("PARITY_WORK")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo.join("parity"));
    let version = std::env::var("PARITY_VERSION").unwrap_or_else(|_| "26.3".to_owned());
    let config = load_config(&repo.join("tools/parity/scenarios.json"))?;
    let regions = repo.join("tools/parity/regions.json");
    let out_dir = work.join("out");
    fs::create_dir_all(&out_dir).map_err(|err| format!("{}: {err}", out_dir.display()))?;

    eprintln!(
        "[parity] vanilla {version}, {} scenarios, {}x{} @ scale {}",
        config.scenarios.len(),
        config.width,
        config.height,
        config.scale
    );
    let runtime = fetch::fetch(&work, &version)?;
    let vanilla = Vanilla::launch(
        &work,
        &runtime,
        config.width,
        config.height,
        config.scale,
    )?;
    eprintln!("[parity] vanilla window {:#x}; waiting for the title screen", vanilla.window);
    vanilla.wait_ready(Duration::from_secs(360))?;

    // `PARITY_ONLY=name` runs just the matching scenarios, for iterating on a
    // single screen without waiting for the whole suite.
    let only = std::env::var("PARITY_ONLY").ok().filter(|s| !s.is_empty());
    let mut failures = Vec::new();
    let mut reports = Vec::new();
    for scenario in &config.scenarios {
        if let Some(only) = &only {
            if !scenario.name.contains(only.as_str()) {
                continue;
            }
        }
        eprintln!("[parity] scenario `{}`", scenario.name);
        reset_to_title(&vanilla)?;

        let (width, height) = vanilla.size()?;
        let gui_width = (width / config.scale) as i32;
        let gui_height = (height / config.scale) as i32;
        for step in &scenario.steps {
            apply(&vanilla, step, gui_width, gui_height)?;
        }

        let vanilla_png = out_dir.join(format!("{}-vanilla.png", scenario.name));
        vanilla.screenshot(&vanilla_png)?;
        let ours_png = out_dir.join(format!("{}-mcrender.png", scenario.name));
        let cursor = scenario
            .cursor
            .as_ref()
            .map(|(x, y)| {
                Ok::<_, String>((
                    support::scalar(x, gui_width, gui_height)? * config.scale as i32,
                    support::scalar(y, gui_width, gui_height)? * config.scale as i32,
                ))
            })
            .transpose()?;
        support::render_mcrender(
            &work,
            &repo,
            &RenderRequest {
                width,
                height,
                scale: config.scale,
                screen: scenario.screen.clone(),
                cursor,
                panorama: config.panorama.clone(),
            },
            &ours_png,
        )?;

        if scenario.render_only {
            let image = support::load_png(&ours_png)?;
            if (image.width, image.height) != (width, height) {
                return Err(format!(
                    "{}: mcrender wrote {}x{}, expected {width}x{height}",
                    scenario.name, image.width, image.height
                ));
            }
            eprintln!("  rendered {}x{} (no vanilla comparison)", image.width, image.height);
            reports.push(json!({
                "name": scenario.name,
                "render_only": true,
                "screen": scenario.screen,
            }));
            continue;
        }

        // The window manager may refuse the requested size; masks and the
        // mcrender frame follow whatever vanilla actually captured.
        let vanilla_image = support::load_png(&vanilla_png)?;
        let ours_image = support::load_png(&ours_png)?;
        let masks = support::load_mask_set(
            &regions,
            &scenario.masks,
            vanilla_image.width,
            vanilla_image.height,
            config.scale,
        )?;
        let comparison = support::compare(&vanilla_image, &ours_image, &masks)?;
        support::write_diff(
            &out_dir.join(format!("{}-diff.png", scenario.name)),
            &vanilla_image,
            &ours_image,
            &masks,
        )?;

        eprintln!(
            "  masked {:5.2}/255  bad {:5.2}%  peak {:3}  worst {}",
            comparison.masked.mean,
            comparison.masked.bad_pct,
            comparison.masked.peak,
            comparison.worst.as_deref().unwrap_or("-")
        );
        for region in &comparison.regions {
            eprintln!(
                "    {:<16} {:6.2}/255  bad {:5.2}%{}",
                region.name,
                region.stat.mean,
                region.stat.bad_pct,
                if region.why.is_empty() {
                    String::new()
                } else {
                    format!("  ({})", region.why)
                }
            );
        }
        if let Some(why) = &scenario.why {
            eprintln!("  report-only: {why}");
        }
        if scenario.strict && !comparison.failures.is_empty() {
            failures.push(format!(
                "{}: {}",
                scenario.name,
                comparison.failures.join("; ")
            ));
        }
        reports.push(json!({
            "name": scenario.name,
            "strict": scenario.strict,
            "masks": scenario.masks,
            "why": scenario.why,
            "masked": {
                "mean_abs": comparison.masked.mean,
                "bad_pct": comparison.masked.bad_pct,
                "peak": comparison.masked.peak,
            },
            "whole_frame_mean_abs": comparison.whole.mean,
            "regions": comparison.regions.iter().map(|region| json!({
                "name": region.name,
                "mean_abs": region.stat.mean,
                "bad_pct": region.stat.bad_pct,
                "peak": region.stat.peak,
                "why": region.why,
            })).collect::<Vec<_>>(),
            "failures": comparison.failures,
        }));
    }

    let report_path = out_dir.join("report.json");
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&json!({
            "version": version,
            "scale": config.scale,
            "panorama": config.panorama,
            "scenarios": reports,
            "failures": failures,
        }))
        .map_err(|err| err.to_string())?,
    )
    .map_err(|err| format!("{}: {err}", report_path.display()))?;
    eprintln!("[parity] report: {}", report_path.display());

    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} scenario(s) outside the pixel budget:\n  {}",
            failures.len(),
            failures.join("\n  ")
        ))
    }
}

#[test]
#[ignore = "boots vanilla Minecraft 26.3 (network + X11 needed)"]
fn pixel_parity() {
    if let Err(error) = run() {
        panic!("pixel parity failed: {error}");
    }
}

// ---------------------------------------------------------------------------
// Fast unit checks (run by plain `cargo test`)
// ---------------------------------------------------------------------------

#[test]
fn mask_expressions_follow_gui_arithmetic() {
    // `w`/`h` are the GUI size; only + - * / and parentheses are understood.
    assert_eq!(support::eval_expr("w/2-51", 821, 894).unwrap(), 359);
    assert_eq!(support::eval_expr("h/4+154", 821, 894).unwrap(), 377);
    assert_eq!(support::eval_expr("w/2+78", 821, 894).unwrap(), 488);
    assert_eq!(support::eval_expr("(w-h)/2", 100, 40).unwrap(), 30);
    assert!(support::eval_expr("w/0", 10, 10).is_err());
    assert!(support::eval_expr("w/2+", 10, 10).is_err());
}

#[test]
fn comparison_masks_regions_and_fails_on_large_differences() {
    let config = serde_json::json!({
        "title": {
            "bad_pixel_delta": 10,
            "max_mean_abs": 1.0,
            "max_bad_pct": 0.0,
            "max_worst_region": 1.0,
            "ignore": [{"name": "branding", "rect": [0, 1, 1, 1], "why": "test"}],
            "regions": [{"name": "left", "rect": [0, 0, 1, 1]}, {"name": "right", "rect": [1, 0, 1, 2]}],
        },
    });
    let path = std::env::temp_dir().join(format!(
        "mcrender-parity-masks-{}.json",
        std::process::id()
    ));
    fs::write(&path, config.to_string()).unwrap();
    // GUI 3x2 at scale 1, then GUI 2x1 at scale 2 for the same pixels.
    let masks = support::load_mask_set(&path, "title", 3, 2, 1).unwrap();
    let _ = fs::remove_file(&path);
    assert_eq!(masks.ignore[0].rect.x, 0);
    assert_eq!(masks.ignore[0].rect.y, 1);
    assert_eq!(masks.regions[1].rect.w, 1);
    assert_eq!(masks.bad_delta, 10);

    let vanilla = support::Png {
        width: 3,
        height: 2,
        rgb: vec![0; 3 * 2 * 3],
    };
    let mut ours = support::Png {
        width: 3,
        height: 2,
        rgb: vec![0; 3 * 2 * 3],
    };
    // Pixel (1, 0) is inside the `right` region; pixel (0, 1) is masked as
    // branding. Both differ from vanilla here.
    ours.rgb[3] = 40;
    ours.rgb[9] = 40;
    let comparison = support::compare(&vanilla, &ours, &masks).unwrap();
    // The masked pixel is dropped: 40 over the five remaining pixels.
    assert_eq!(comparison.masked.pixels, 5);
    assert!((comparison.masked.mean - 8.0).abs() < 1e-9);
    // The whole frame still counts all six pixels.
    assert!((comparison.whole.mean - 80.0 / 6.0).abs() < 1e-9);
    let right = comparison
        .regions
        .iter()
        .find(|region| region.name == "right")
        .unwrap();
    assert!(right.stat.mean > 0.0);
    assert!(!comparison.failures.is_empty());
}
