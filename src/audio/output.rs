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

fn candidates(backend: Backend) -> &'static [Backend] {
    match backend {
        Backend::Auto => &[Backend::OpenAl, Backend::Alsa],
        Backend::OpenAl => &[Backend::OpenAl],
        Backend::Alsa => &[Backend::Alsa],
        Backend::Null => &[],
    }
}

fn open_one(candidate: Backend, device: &str) -> Result<Box<dyn Output>, String> {
    match candidate {
        Backend::OpenAl => {
            openal::OpenAl::open(device).map(|device| Box::new(device) as Box<dyn Output>)
        }
        Backend::Alsa => alsa::Alsa::open(device).map(|device| Box::new(device) as Box<dyn Output>),
        Backend::Auto | Backend::Null => Ok(Box::new(null::Null::new()) as Box<dyn Output>),
    }
}

/// Open the requested device for `backend` (`""` is the system default). Each
/// failure is reported and the next candidate is tried, ending with the silent
/// device, so a missing sound card never stops the renderer.
pub fn open_named(backend: Backend, device: &str) -> Box<dyn Output> {
    for candidate in candidates(backend) {
        match open_one(*candidate, device) {
            Ok(device) => return device,
            Err(err) => eprintln!("[sound] {}: {err}", candidate.label()),
        }
    }
    Box::new(null::Null::new())
}

/// Try the device again after the previous one was lost, without falling back
/// to the silent device: a suspended laptop or a replugged headset must be
/// picked back up, and the caller needs to know whether it worked. The joined
/// errors are returned instead of printed, so a device that stays away is not
/// reported on every retry.
pub fn reopen(backend: Backend, device: &str) -> Result<Box<dyn Output>, String> {
    let mut errors = Vec::new();
    for candidate in candidates(backend) {
        match open_one(*candidate, device) {
            Ok(device) => return Ok(device),
            Err(err) => errors.push(format!("{}: {err}", candidate.label())),
        }
    }
    if errors.is_empty() {
        errors.push("the silent backend has no device to reopen".to_owned());
    }
    Err(errors.join("; "))
}
