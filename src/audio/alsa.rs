//! ALSA output on Linux, loaded at run time from `libasound.so.2`.
//!
//! This is the fallback when OpenAL is not installed. ALSA paces the mixer by
//! itself: `snd_pcm_writei` blocks while the device's 100 ms buffer is full,
//! so the mixer decodes ahead and never spins.

use std::ffi::{c_void, CStr, CString};

use libloading::Library;

use crate::audio::{Output, SAMPLE_RATE};

type SndPcmOpen = unsafe extern "C" fn(*mut *mut c_void, *const i8, i32, i32) -> i32;
type SndPcmSetParams =
    unsafe extern "C" fn(*mut c_void, i32, i32, u32, u32, i32, u32) -> i32;
type SndPcmWritei = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> isize;
type SndPcmRecover = unsafe extern "C" fn(*mut c_void, i32, i32) -> i32;
type SndPcmClose = unsafe extern "C" fn(*mut c_void) -> i32;
type SndStrerror = unsafe extern "C" fn(i32) -> *const i8;

const SND_PCM_STREAM_PLAYBACK: i32 = 0;
const SND_PCM_ACCESS_RW_INTERLEAVED: i32 = 3;
const SND_PCM_FORMAT_S16_LE: i32 = 2;
/// Buffer a tenth of a second: enough to ride out a scheduler hiccup without
/// adding audible latency to a click.
const LATENCY_MICROSECONDS: u32 = 100_000;

/// Devices to try in order; `default` is the desktop's configured route.
const DEVICES: [&str; 3] = ["default", "sysdefault", "plughw:0"];

struct Api {
    snd_pcm_open: SndPcmOpen,
    snd_pcm_set_params: SndPcmSetParams,
    snd_pcm_writei: SndPcmWritei,
    snd_pcm_recover: SndPcmRecover,
    snd_pcm_close: SndPcmClose,
    snd_strerror: SndStrerror,
}

pub struct Alsa {
    /// Kept alive for every function pointer in `api`.
    library: Library,
    api: Api,
    pcm: *mut c_void,
    name: String,
}

// The handle is opened on the UI thread and then moved to the mixer thread,
// which is the only thread that writes to it afterwards.
unsafe impl Send for Alsa {}

fn load<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
    // SAFETY: the caller passes the function pointer type each symbol has.
    let symbol = unsafe { library.get::<T>(name.as_bytes()) }
        .map_err(|err| format!("{name}: {err}"))?;
    Ok(*symbol)
}

fn api(library: &Library) -> Result<Api, String> {
    Ok(Api {
        snd_pcm_open: load(library, "snd_pcm_open")?,
        snd_pcm_set_params: load(library, "snd_pcm_set_params")?,
        snd_pcm_writei: load(library, "snd_pcm_writei")?,
        snd_pcm_recover: load(library, "snd_pcm_recover")?,
        snd_pcm_close: load(library, "snd_pcm_close")?,
        snd_strerror: load(library, "snd_strerror")?,
    })
}

/// Device names for `Options.audioDevice`: the routes the fallback chain
/// already tries.
pub fn devices() -> Vec<String> {
    DEVICES.iter().map(|device| (*device).to_owned()).collect()
}

impl Alsa {
    /// Open `device`; when it cannot be opened (or is empty, the system
    /// default) the usual chain is tried, so a pinned device that is gone
    /// never leaves the renderer without sound.
pub fn open(device: &str) -> Result<Self, String> {
        let library = unsafe { Library::new("libasound.so.2") }
            .or_else(|_| unsafe { Library::new("libasound.so") })
            .map_err(|err| format!("libasound.so.2: {err}"))?;
        let api = api(&library)?;
        let mut errors = Vec::new();
        let mut pcm = std::ptr::null_mut();
        let mut opened = "";
        let mut candidates: Vec<&str> = Vec::new();
        if !device.is_empty() {
            candidates.push(device);
        }
        candidates.extend(DEVICES);
        for candidate in candidates {
            let Ok(name) = CString::new(candidate) else {
                continue;
            };
            let status = unsafe {
                (api.snd_pcm_open)(
                    &mut pcm,
                    name.as_ptr() as *const i8,
                    SND_PCM_STREAM_PLAYBACK,
                    0,
                )
            };
            if status >= 0 {
                opened = candidate;
                break;
            }
            let message = unsafe {
                let pointer = (api.snd_strerror)(status);
                if pointer.is_null() {
                    status.to_string()
                } else {
                    // `c_char` is unsigned on some targets (aarch64 Linux)
                    // and signed on others (macOS, Windows), so the C string
                    // pointer is cast to `c_char` rather than to `i8`.
                    CStr::from_ptr(pointer.cast::<std::ffi::c_char>())
                        .to_string_lossy()
                        .into_owned()
                }
            };
            errors.push(format!("{candidate}: {message}"));
        }
        if pcm.is_null() {
            return Err(errors.join("; "));
        }
        let status = unsafe {
            (api.snd_pcm_set_params)(
                pcm,
                SND_PCM_FORMAT_S16_LE,
                SND_PCM_ACCESS_RW_INTERLEAVED,
                2,
                SAMPLE_RATE,
                // Let ALSA resample if the card cannot run at 48 kHz.
                1,
                LATENCY_MICROSECONDS,
            )
        };
        if status < 0 {
            unsafe { (api.snd_pcm_close)(pcm) };
            return Err(format!("{opened}: cannot configure the stream ({status})"));
        }
        Ok(Self {
            library,
            api,
            pcm,
            name: format!("ALSA ({opened})"),
        })
    }
}

impl Output for Alsa {
    fn name(&self) -> &str {
        &self.name
    }

    fn write(&mut self, samples: &[i16]) -> bool {
        let mut written = 0usize;
        let frames = samples.len() / 2;
        while written < frames {
            let status = unsafe {
                (self.api.snd_pcm_writei)(
                    self.pcm,
                    samples[written * 2..].as_ptr() as *const c_void,
                    frames - written,
                )
            };
            if status < 0 {
                // An underrun (or a suspended device) is recoverable: prepare
                // the stream and retry the block once.
                let recovered = unsafe {
                    (self.api.snd_pcm_recover)(self.pcm, status as i32, 1)
                };
                if recovered < 0 {
                    return false;
                }
                continue;
            }
            if status == 0 {
                return false;
            }
            written += status as usize;
        }
        true
    }
}

impl Drop for Alsa {
    fn drop(&mut self) {
        unsafe {
            (self.api.snd_pcm_close)(self.pcm);
        }
        let _ = &self.library;
    }
}
