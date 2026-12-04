//! Output devices: OpenAL when the runtime provides it, ALSA on Linux, and a
//! silent device as the last resort.
//!
//! Every backend consumes the same 48 kHz stereo 16-bit stream, so the mixer
//! does not know or care which one is playing.

use crate::audio::{alsa, null, openal, Backend};

pub trait Output: Send {
    /// Human-readable device name, e.g. `OpenAL (OpenAL Soft, 1.23.1)`.
    fn name(&self) -> &str;
    /// Write one block of interleaved stereo samples. Returns false when the
    /// device died; the mixer then continues on the silent device.
    fn write(&mut self, samples: &[i16]) -> bool;
}

/// Devices `backend` can open, in the order the Device row cycles them. An
/// empty name is the system default, which vanilla labels
/// `options.audioDevice.default`.
pub fn devices(backend: Backend) -> Vec<String> {
    match backend {
        Backend::OpenAl => openal::devices(),
        Backend::Alsa => alsa::devices(),
        Backend::Null => Vec::new(),
        // The device that plays when nothing is pinned decides the list.
        Backend::Auto => {
            let openal = openal::devices();
            if openal.is_empty() {
                alsa::devices()
            } else {
                openal
            }
        }
    }
}

/// Open the requested device for `backend` (`""` is the system default). Each
/// failure is reported and the next candidate is tried, ending with the silent
/// device, so a missing sound card never stops the renderer.
pub fn open_named(backend: Backend, device: &str) -> Box<dyn Output> {
    let candidates: &[Backend] = match backend {
        Backend::Auto => &[Backend::OpenAl, Backend::Alsa],
        Backend::OpenAl => &[Backend::OpenAl],
        Backend::Alsa => &[Backend::Alsa],
        Backend::Null => &[],
    };
    for candidate in candidates {
        let opened = match candidate {
            Backend::OpenAl => {
                openal::OpenAl::open(device).map(|device| Box::new(device) as Box<dyn Output>)
            }
            Backend::Alsa => {
                alsa::Alsa::open(device).map(|device| Box::new(device) as Box<dyn Output>)
            }
            Backend::Auto | Backend::Null => Ok(Box::new(null::Null::new()) as Box<dyn Output>),
        };
        match opened {
            Ok(device) => return device,
            Err(err) => eprintln!("[sound] {}: {err}", candidate.label()),
        }
    }
    Box::new(null::Null::new())
}
