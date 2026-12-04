//! Silent output: keeps the mixer's clock when no device could be opened, and
//! takes over from a device that dies mid-session.

use std::time::Duration;

use crate::audio::{Output, SAMPLE_RATE};

pub struct Null {
    name: &'static str,
}

impl Null {
    pub fn new() -> Self {
        Self { name: "Silent (no audio device)" }
    }
}

impl Default for Null {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for Null {
    fn name(&self) -> &str {
        self.name
    }

    fn write(&mut self, samples: &[i16]) -> bool {
        // Pace the mixer exactly like a real device would, so a silent session
        // does not spin a core.
        let frames = samples.len() / 2;
        let period = frames.max(1) as f64 / SAMPLE_RATE as f64;
        if frames > 0 {
            std::thread::sleep(Duration::from_secs_f64(period));
        }
        true
    }
}
