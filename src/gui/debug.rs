//! `--debug` overlay: frame rate and a rolling frame-time chart at the top
//! left, and a resident-memory chart at the top right.
//!
//! Drawn through the same backend-agnostic draw list as the menus, after the
//! screen, so it sits above everything on every backend.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::assets::Assets;
use crate::gfx::Painter;
use crate::gui::Rect;

const HISTORY: usize = 120;
const PANEL_WIDTH: i32 = 128;
const PANEL_HEIGHT: i32 = 50;
/// A full-height bar in the chart; 30 fps.
const CHART_CEILING_MS: f32 = 33.3;

pub struct FrameStats {
    history: VecDeque<f32>,
}

impl FrameStats {
    pub fn new() -> Self {
        Self {
            history: VecDeque::with_capacity(HISTORY),
        }
    }

    /// Record a frame interval in seconds.
    pub fn push(&mut self, seconds: f32) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(seconds.clamp(0.0, 0.25));
    }

    pub fn average_ms(&self) -> f32 {
        if self.history.is_empty() {
            return 0.0;
        }
        let total: f32 = self.history.iter().sum();
        total / self.history.len() as f32 * 1000.0
    }

    pub fn fps(&self) -> f32 {
        let ms = self.average_ms();
        if ms > 0.0 {
            1000.0 / ms
        } else {
            0.0
        }
    }
}

/// Resident memory, sampled once a second. The chart is deliberately coarse:
/// the point is to see a menu that allocates every frame, not to profile.
pub struct MemoryStats {
    history: VecDeque<f32>,
    current: f32,
    last_sample: Instant,
}

impl MemoryStats {
    pub fn new() -> Self {
        Self {
            history: VecDeque::with_capacity(HISTORY),
            current: 0.0,
            // Sample on the first frame instead of waiting a full second.
            last_sample: Instant::now() - Duration::from_secs(1),
        }
    }

    /// Sample the process once per second; cheap enough to call every frame.
    pub fn sample(&mut self) {
        if self.last_sample.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_sample = Instant::now();
        self.current = resident_megabytes();
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.current);
    }

    pub fn current(&self) -> f32 {
        self.current
    }

    /// Largest sample in the history, used as the chart's ceiling.
    fn peak(&self) -> f32 {
        self.history.iter().copied().fold(0.0, f32::max)
    }
}

/// Resident set size in MiB, or 0 where the platform does not expose it (the
/// panel is simply skipped then).
#[cfg(target_os = "linux")]
fn resident_megabytes() -> f32 {
    // `VmRSS` is in KiB and independent of the page size.
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return 0.0;
    };
    status
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix("VmRSS:")?;
            let kib: f32 = rest.trim().trim_end_matches(" kB").trim().parse().ok()?;
            Some(kib / 1024.0)
        })
        .unwrap_or(0.0)
}

#[cfg(not(target_os = "linux"))]
fn resident_megabytes() -> f32 {
    0.0
}

pub fn draw(
    painter: &mut Painter,
    assets: &Assets,
    stats: &FrameStats,
    memory: &MemoryStats,
    width: i32,
) {
    draw_memory(painter, assets, memory, width);
    let panel = Rect::new(2, 2, PANEL_WIDTH, PANEL_HEIGHT);
    painter.fill(&assets.white, panel, 0xAA00_0000);

    let fps = format!("{} fps", stats.fps().round() as i32);
    assets.font.draw(painter, &fps, 5, 5, 0xFFFF_FFFF, true);

    let time = format!("{:.1} ms", stats.average_ms());
    let time_x = PANEL_WIDTH - 4 - assets.font.width(&time);
    assets.font.draw(painter, &time, time_x, 5, 0xFFB0_FFB0, true);

    // Newest sample on the right, one 1 px column per frame. Every sample gets
    // its own bar: the pair-averaging that used to halve the quads shifted by
    // one sample per frame, so a column alternated between two frames and the
    // chart looked like two of them stacked. 118 fills a frame is cheap.
    let chart = Rect::new(5, 16, PANEL_WIDTH - 10, PANEL_HEIGHT - 20);
    let baseline = chart.y + chart.h;
    let count = stats.history.len().min(chart.w as usize);
    for (offset, seconds) in stats.history.iter().rev().take(count).enumerate() {
        let ms = seconds * 1000.0;
        let height = ((ms / CHART_CEILING_MS).clamp(0.0, 1.0) * chart.h as f32).round() as i32;
        let color = if ms <= 16.7 {
            0xFF55_FF55
        } else if ms <= CHART_CEILING_MS {
            0xFFFF_FF55
        } else {
            0xFFFF_5555
        };
        let x = chart.x + chart.w - 1 - offset as i32;
        if height > 0 {
            painter.fill(
                &assets.white,
                Rect::new(x, baseline - height, 1, height),
                color,
            );
        }
    }
}

/// Bar colour of the memory chart: a teal → blue → violet ramp. It is
/// deliberately away from the frame chart's green/amber/red, so the two panels
/// never read as the same metric, and each bar is tinted by its height against
/// the chart ceiling.
fn memory_color(mib: f32, ceiling: f32) -> u32 {
    let ratio = (mib / ceiling).clamp(0.0, 1.0);
    let (from, to, t): (u32, u32, f32) = if ratio < 0.5 {
        (0xFF2E_D9C4, 0xFF2F_8FEB, ratio * 2.0)
    } else {
        (0xFF2F_8FEB, 0xFFA6_5CFF, (ratio - 0.5) * 2.0)
    };
    let mix = |shift: u32| {
        let a = ((from >> shift) & 0xFF) as f32;
        let b = ((to >> shift) & 0xFF) as f32;
        (a + (b - a) * t).round() as u32
    };
    0xFF00_0000 | (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn draw_memory(painter: &mut Painter, assets: &Assets, memory: &MemoryStats, width: i32) {
    if memory.current() <= 0.0 || width < PANEL_WIDTH * 2 {
        return;
    }
    let panel = Rect::new(width - PANEL_WIDTH - 2, 2, PANEL_WIDTH, PANEL_HEIGHT);
    painter.fill(&assets.white, panel, 0xAA00_0000);

    let label = format!("{:.0} MB", memory.current());
    assets.font.draw(painter, &label, panel.x + 3, 5, 0xFFFF_FFFF, true);
    // The peak is the chart's ceiling, so a slow leak fills the bars or climbs
    // to the top instead of looking flat.
    let ceiling = memory.peak().max(64.0);
    let peak = format!("{:.0}", ceiling);
    let peak_x = panel.x + panel.w - 4 - assets.font.width(&peak);
    assets.font.draw(painter, &peak, peak_x, 5, 0xFFA6_5CFF, true);

    let chart = Rect::new(
        panel.x + 3,
        16,
        panel.w - 6,
        PANEL_HEIGHT - 20,
    );
    let baseline = chart.y + chart.h;
    let count = memory.history.len().min(chart.w as usize);
    for (offset, mib) in memory.history.iter().rev().take(count).enumerate() {
        let height = ((mib / ceiling).clamp(0.0, 1.0) * chart.h as f32).round() as i32;
        let x = chart.x + chart.w - 1 - offset as i32;
        if height > 0 {
            painter.fill(
                &assets.white,
                Rect::new(x, baseline - height, 1, height),
                memory_color(*mib, ceiling),
            );
        }
    }
}
