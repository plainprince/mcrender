//! OpenAL output, loaded at run time.
//!
//! The library is opened with `libloading`, so a machine without OpenAL (or
//! with an old one) still starts the renderer and falls back to the next
//! device instead of failing to link. OpenAL Soft is the implementation on
//! Linux and Windows, Apple's OpenAL on macOS; both take the same 1.1 calls.

use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use libloading::Library;

use crate::audio::{Output, BLOCK_FRAMES, SAMPLE_RATE};

type AlcOpenDevice = unsafe extern "C" fn(*const i8) -> *mut c_void;
type AlcCloseDevice = unsafe extern "C" fn(*mut c_void) -> i8;
type AlcCreateContext = unsafe extern "C" fn(*mut c_void, *const i32) -> *mut c_void;
type AlcDestroyContext = unsafe extern "C" fn(*mut c_void);
type AlcMakeContextCurrent = unsafe extern "C" fn(*mut c_void) -> i8;
type AlGenSources = unsafe extern "C" fn(i32, *mut u32);
type AlDeleteSources = unsafe extern "C" fn(i32, *const u32);
type AlGenBuffers = unsafe extern "C" fn(i32, *mut u32);
type AlDeleteBuffers = unsafe extern "C" fn(i32, *const u32);
type AlBufferData = unsafe extern "C" fn(u32, i32, *const c_void, i32, i32);
type AlSourcei = unsafe extern "C" fn(u32, i32, i32);
type AlGetSourcei = unsafe extern "C" fn(u32, i32, *mut i32);
type AlSourcePlay = unsafe extern "C" fn(u32);
type AlSourceStop = unsafe extern "C" fn(u32);
type AlSourceQueueBuffers = unsafe extern "C" fn(u32, i32, *const u32);
type AlSourceUnqueueBuffers = unsafe extern "C" fn(u32, i32, *mut u32);
type AlGetString = unsafe extern "C" fn(i32) -> *const i8;
type AlcGetString = unsafe extern "C" fn(*mut c_void, i32) -> *const i8;
type AlcIsExtensionPresent = unsafe extern "C" fn(*mut c_void, *const i8) -> u8;
type AlcGetIntegerv = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32);

/// `ALC_FREQUENCY`: run the device at the mixer's rate, so the device does
/// not resample the stream it is given.
const ALC_FREQUENCY: i32 = 0x1007;
const AL_FORMAT_STEREO16: i32 = 0x1103;
const AL_SOURCE_RELATIVE: i32 = 0x0202;
const AL_BUFFERS_PROCESSED: i32 = 0x1016;
const AL_SOURCE_STATE: i32 = 0x1010;
const AL_PLAYING: i32 = 0x1012;
const AL_VENDOR: i32 = 0xB001;
const AL_VERSION: i32 = 0xB002;
/// `alcGetString(NULL, ALC_DEVICE_SPECIFIER)`: the names `alcOpenDevice`
/// accepts. OpenAL Soft prefixes every one with "OpenAL Soft on ".
const ALC_DEVICE_SPECIFIER: i32 = 0x1005;
/// `ALC_CONNECTED`: 0 once the hardware behind an open device has gone away
/// (a suspended laptop, an unplugged headset).
const ALC_CONNECTED: i32 = 0x0313;
/// `ALC_ALL_DEVICES_SPECIFIER`, the full list when `ALC_ENUMERATE_ALL_EXT`
/// is present.
const ALC_ALL_DEVICES_SPECIFIER: i32 = 0x1013;
/// Prefix the Device row hides, as vanilla's label does.
pub const OPENAL_SOFT_PREFIX: &str = "OpenAL Soft on ";

/// Buffers in flight: three blocks (~32 ms) keeps a click immediate while
/// giving the mixer room to decode the next block without stalling.
const BUFFERS: usize = 3;

/// Library names in the order the platform installs them.
/// Library a first launch installed, when the system has no OpenAL at all.
static LOCAL: OnceLock<PathBuf> = OnceLock::new();

const LIBRARIES: [&str; 5] = [
    "libopenal.so.1",
    "libopenal.so",
    "OpenAL32.dll",
    "/System/Library/Frameworks/OpenAL.framework/OpenAL",
    "OpenAL.framework/OpenAL",
];

struct Api {
    alc_open_device: AlcOpenDevice,
    alc_close_device: AlcCloseDevice,
    alc_create_context: AlcCreateContext,
    alc_destroy_context: AlcDestroyContext,
    alc_make_context_current: AlcMakeContextCurrent,
    al_gen_sources: AlGenSources,
    al_delete_sources: AlDeleteSources,
    al_gen_buffers: AlGenBuffers,
    al_delete_buffers: AlDeleteBuffers,
    al_buffer_data: AlBufferData,
    al_sourcei: AlSourcei,
    al_get_sourcei: AlGetSourcei,
    al_source_play: AlSourcePlay,
    al_source_stop: AlSourceStop,
    al_source_queue_buffers: AlSourceQueueBuffers,
    al_source_unqueue_buffers: AlSourceUnqueueBuffers,
    al_get_string: AlGetString,
    alc_get_integer: AlcGetIntegerv,
}

pub struct OpenAl {
    /// Kept alive for every function pointer in `api`.
    library: Library,
    api: Api,
    device: *mut c_void,
    context: *mut c_void,
    source: u32,
    buffers: Vec<u32>,
    /// Buffers not queued on the source.
    free: Vec<u32>,
    name: String,
    /// The implementation answered `ALC_CONNECTED` with 1 at open, so the
    /// query can be trusted to report the device going away later. An
    /// implementation without the query answers 0 even while playing.
    tracks_connection: bool,
}

// The device is opened on the UI thread and then moved to the mixer thread,
// which is the only thread that ever calls into OpenAL afterwards.
unsafe impl Send for OpenAl {}

fn open_system() -> Result<Library, String> {
    let mut errors = Vec::new();
    for name in LIBRARIES {
        match unsafe { Library::new(name) } {
            Ok(library) => return Ok(library),
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }
    Err(errors.join("; "))
}

/// The system's OpenAL first — a distribution package stays the one in use —
/// then the copy the first launch installed into the asset root.
fn open_library() -> Result<Library, String> {
    let system = open_system();
    if system.is_ok() {
        return system;
    }
    if let Some(path) = LOCAL.get() {
        if let Ok(library) = unsafe { Library::new(path) } {
            return Ok(library);
        }
    }
    system
}

/// True when the system's own OpenAL is installed and opens.
pub fn available() -> bool {
    open_system().is_ok()
}

/// True when every call this renderer makes resolves in `path`, so a
/// wrong-architecture or half-written file is refused up front instead of
/// failing while a sound is playing.
pub fn loads(path: &Path) -> bool {
    match unsafe { Library::new(path) } {
        Ok(library) => api(&library).is_ok(),
        Err(_) => false,
    }
}

/// Use the library the first launch installed into the asset root.
pub fn set_local_library(path: PathBuf) {
    let _ = LOCAL.set(path);
}

fn load<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
    // SAFETY: the caller passes the function pointer type each symbol really
    // has; a missing symbol is reported instead of dereferenced.
    let symbol = unsafe { library.get::<T>(name.as_bytes()) }
        .map_err(|err| format!("{name}: {err}"))?;
    Ok(*symbol)
}

fn api(library: &Library) -> Result<Api, String> {
    Ok(Api {
        alc_open_device: load(library, "alcOpenDevice")?,
        alc_close_device: load(library, "alcCloseDevice")?,
        alc_create_context: load(library, "alcCreateContext")?,
        alc_destroy_context: load(library, "alcDestroyContext")?,
        alc_make_context_current: load(library, "alcMakeContextCurrent")?,
        al_gen_sources: load(library, "alGenSources")?,
        al_delete_sources: load(library, "alDeleteSources")?,
        al_gen_buffers: load(library, "alGenBuffers")?,
        al_delete_buffers: load(library, "alDeleteBuffers")?,
        al_buffer_data: load(library, "alBufferData")?,
        al_sourcei: load(library, "alSourcei")?,
        al_get_sourcei: load(library, "alGetSourcei")?,
        al_source_play: load(library, "alSourcePlay")?,
        al_source_stop: load(library, "alSourceStop")?,
        al_source_queue_buffers: load(library, "alSourceQueueBuffers")?,
        al_source_unqueue_buffers: load(library, "alSourceUnqueueBuffers")?,
        al_get_string: load(library, "alGetString")?,
        alc_get_integer: load(library, "alcGetIntegerv")?,
    })
}

/// Device names for `Options.audioDevice`, `` when OpenAL cannot be loaded
/// (the caller then asks the ALSA list).
pub fn devices() -> Vec<String> {
    let Ok(library) = open_library() else {
        return Vec::new();
    };
    let (Ok(get_string), Ok(is_extension_present)) = (
        load::<AlcGetString>(&library, "alcGetString"),
        load::<AlcIsExtensionPresent>(&library, "alcIsExtensionPresent"),
    ) else {
        return Vec::new();
    };
    unsafe {
        const ENUMERATE_ALL: &[u8] = b"ALC_ENUMERATE_ALL_EXT\0";
        let specifier = if (is_extension_present)(
            std::ptr::null_mut(),
            ENUMERATE_ALL.as_ptr() as *const i8,
        ) != 0
        {
            ALC_ALL_DEVICES_SPECIFIER
        } else {
            ALC_DEVICE_SPECIFIER
        };
        let pointer = (get_string)(std::ptr::null_mut(), specifier);
        if pointer.is_null() {
            return Vec::new();
        }
        // A double-NUL terminated list of C strings.
        let mut names = Vec::new();
        let mut cursor = pointer;
        loop {
            let name = CStr::from_ptr(cursor.cast::<std::ffi::c_char>());
            if name.is_empty() {
                break;
            }
            names.push(name.to_string_lossy().into_owned());
            cursor = cursor.add(name.to_bytes_with_nul().len());
        }
        names
    }
}

impl OpenAl {
    pub fn open(device: &str) -> Result<Self, String> {
        let library = open_library()?;
        let api = api(&library)?;
        // `None` asks for the system default device.
        let name = if device.is_empty() {
            None
        } else {
            Some(CString::new(device).map_err(|err| format!("{device}: {err}"))?)
        };
        let (device, context) = unsafe {
            let pointer = name.as_ref().map_or(std::ptr::null(), |name| {
                name.as_ptr() as *const i8
            });
            let device = (api.alc_open_device)(pointer);
            if device.is_null() {
                return Err("no audio device".to_owned());
            }
            let attributes = [ALC_FREQUENCY, SAMPLE_RATE as i32, 0];
            let mut context = (api.alc_create_context)(device, attributes.as_ptr());
            if context.is_null() {
                context = (api.alc_create_context)(device, std::ptr::null());
            }
            if context.is_null() {
                (api.alc_close_device)(device);
                return Err("no context could be created".to_owned());
            }
            if (api.alc_make_context_current)(context) == 0 {
                (api.alc_destroy_context)(context);
                (api.alc_close_device)(device);
                return Err("no context could be made current".to_owned());
            }
            (device, context)
        };
        let mut connected = 0i32;
        let tracks_connection = unsafe {
            (api.alc_get_integer)(device, ALC_CONNECTED, 1, &mut connected);
            connected != 0
        };
        let mut source = 0u32;
        let mut buffers = vec![0u32; BUFFERS];
        unsafe {
            (api.al_gen_sources)(1, &mut source);
            (api.al_gen_buffers)(BUFFERS as i32, buffers.as_mut_ptr());
        }
        if source == 0 {
            unsafe {
                (api.alc_make_context_current)(std::ptr::null_mut());
                (api.alc_destroy_context)(context);
                (api.alc_close_device)(device);
            }
            return Err("no source could be created".to_owned());
        }
        let name = unsafe {
            let string = |value: i32| {
                let pointer = (api.al_get_string)(value);
                if pointer.is_null() {
                    String::new()
                } else {
                    // `c_char` is unsigned on some targets and signed on others.
                    CStr::from_ptr(pointer.cast::<std::ffi::c_char>())
                        .to_string_lossy()
                        .into_owned()
                }
            };
            let vendor = string(AL_VENDOR);
            let version = string(AL_VERSION);
            // The source is a 2D one: the panorama is the menu background,
            // there is no listener to place a sound in.
            (api.al_sourcei)(source, AL_SOURCE_RELATIVE, 1);
            if vendor.is_empty() {
                "OpenAL".to_owned()
            } else {
                format!("OpenAL ({vendor}, {version})") 
            }
        };
        let free = buffers.clone();
        Ok(Self {
            library,
            api,
            device,
            context,
            source,
            buffers,
            free,
            name,
            tracks_connection,
        })
    }

    /// `ALC_CONNECTED`: OpenAL Soft clears it when the device behind the
    /// context disappears, and the context never produces sound again, so the
    /// mixer is told to replace it instead of writing into a dead stream.
    fn connected(&self) -> bool {
        let mut value = 0i32;
        unsafe {
            (self.api.alc_get_integer)(self.device, ALC_CONNECTED, 1, &mut value);
        }
        value != 0
    }

    /// Requeue buffers the device has finished with.
    fn recycle(&mut self) {
        let mut processed = 0i32;
        unsafe {
            (self.api.al_get_sourcei)(self.source, AL_BUFFERS_PROCESSED, &mut processed);
            while processed > 0 {
                let mut buffer = 0u32;
                (self.api.al_source_unqueue_buffers)(self.source, 1, &mut buffer);
                if buffer != 0 {
                    self.free.push(buffer);
                }
                processed -= 1;
            }
        }
    }

    fn playing(&self) -> bool {
        let mut state = 0i32;
        unsafe {
            (self.api.al_get_sourcei)(self.source, AL_SOURCE_STATE, &mut state);
        }
        state == AL_PLAYING
    }
}

impl Output for OpenAl {
    fn name(&self) -> &str {
        &self.name
    }

    fn write(&mut self, samples: &[i16]) -> bool {
        if self.tracks_connection && !self.connected() {
            return false;
        }
        self.recycle();
        if self.free.is_empty() {
            // The queue is full: wait for the block that is playing now. A
            // device that never returns a buffer is considered dead.
            let mut waited = 0;
            while self.free.is_empty() && waited < 100 {
                std::thread::sleep(Duration::from_millis(1));
                self.recycle();
                waited += 1;
            }
            if self.free.is_empty() {
                return false;
            }
        }
        let Some(buffer) = self.free.pop() else {
            return false;
        };
        let frames = samples.len() / 2;
        if frames != BLOCK_FRAMES {
            // The mixer always writes whole blocks; anything else would make
            // one buffer a different length than the others.
            return true;
        }
        unsafe {
            (self.api.al_buffer_data)(
                buffer,
                AL_FORMAT_STEREO16,
                samples.as_ptr() as *const c_void,
                (samples.len() * 2) as i32,
                SAMPLE_RATE as i32,
            );
            (self.api.al_source_queue_buffers)(self.source, 1, &buffer);
        }
        if !self.playing() {
            unsafe { (self.api.al_source_play)(self.source) };
        }
        true
    }
}

impl Drop for OpenAl {
    fn drop(&mut self) {
        unsafe {
            (self.api.al_source_stop)(self.source);
            (self.api.al_delete_sources)(1, &self.source);
            (self.api.al_delete_buffers)(self.buffers.len() as i32, self.buffers.as_ptr());
            (self.api.alc_make_context_current)(std::ptr::null_mut());
            (self.api.alc_destroy_context)(self.context);
            (self.api.alc_close_device)(self.device);
        }
        let _ = &self.library;
    }
}
