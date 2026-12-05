//! Minimal Xlib/XTest binding for the parity harness.
//!
//! The harness has to find vanilla's window by PID, size it, move the pointer
//! and type into it. `xdotool` is not guaranteed to exist (and not at all on
//! CI images), so the handful of Xlib entry points needed are loaded from the
//! system libraries through `libloading` (already a dependency).

#![allow(dead_code)]

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::slice;
use std::time::Duration;

pub type Result<T> = std::result::Result<T, String>;

type FnOpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type FnDefaultRootWindow = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type FnDefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnQueryTree = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_ulong,
    *mut c_uint,
) -> c_int;
type FnFetchName = unsafe extern "C" fn(*mut c_void, c_ulong, *mut *mut c_char) -> c_int;
type FnFree = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnInternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
type FnGetWindowProperty = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_long,
    c_long,
    c_int,
    c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_void,
) -> c_int;
type FnGetWindowAttributes = unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void) -> c_int;
type FnSetInputFocus = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_ulong) -> c_int;
type FnRaiseWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type FnMoveResizeWindow =
    unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int;
type FnFlush = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSync = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnKeysymToKeycode = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;
type FnTestKey = unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int;
type FnTestMotion = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_ulong) -> c_int;
type FnTestButton = unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int;


const REVERT_TO_POINTER_ROOT: c_int = 1;
const ZPIXMAP: c_int = 2;
const XA_CARDINAL: c_ulong = 6;
const CURRENT_TIME: c_ulong = 0;

pub const KEY_ESCAPE: c_ulong = 0xFF1B;
pub const KEY_F2: c_ulong = 0xFFBF;

/// An X11 display plus the entry points the harness uses.
pub struct X11 {
    _xlib: libloading::Library,
    _xtst: libloading::Library,
    display: *mut c_void,
    screen: c_int,
    root: c_ulong,
    open_display: FnOpenDisplay,
    default_root_window: FnDefaultRootWindow,
    query_tree: FnQueryTree,
    fetch_name: FnFetchName,
    free: FnFree,
    intern_atom: FnInternAtom,
    get_window_property: FnGetWindowProperty,
    get_window_attributes: FnGetWindowAttributes,
    set_input_focus: FnSetInputFocus,
    raise_window: FnRaiseWindow,
    move_resize_window: FnMoveResizeWindow,
    flush: FnFlush,
    sync: FnSync,
    keysym_to_keycode: FnKeysymToKeycode,
    test_key: FnTestKey,
    test_motion: FnTestMotion,
    test_button: FnTestButton,
}

unsafe fn load<T: Copy + 'static>(library: &libloading::Library, name: &[u8]) -> Result<T> {
    // SAFETY: the caller names a symbol whose C signature matches `T`; every
    // symbol below is part of the stable Xlib/XTest ABI.
    unsafe { library.get::<T>(name) }
        .map(|symbol| *symbol)
        .map_err(|err| format!("{}: {err}", String::from_utf8_lossy(name)))
}

impl X11 {
    /// Connect to the display named by `DISPLAY`.
    pub fn open() -> Result<Self> {
        if std::env::var_os("DISPLAY").is_none() {
            return Err(
                "DISPLAY is not set; vanilla needs an X11 display (use xvfb-run on a headless machine)"
                    .to_owned(),
            );
        }
        let xlib = unsafe { libloading::Library::new("libX11.so.6") }
            .map_err(|err| format!("libX11.so.6: {err}"))?;
        let xtst = unsafe { libloading::Library::new("libXtst.so.6") }
            .map_err(|err| format!("libXtst.so.6: {err}"))?;
        // SAFETY: standard Xlib symbols with the signatures declared above.
        unsafe {
            let open_display: FnOpenDisplay = load(&xlib, b"XOpenDisplay\0")?;
            let display = open_display(std::ptr::null());
            if display.is_null() {
                return Err(format!(
                    "cannot open X display {:?}",
                    std::env::var("DISPLAY").unwrap_or_default()
                ));
            }
            let default_root_window: FnDefaultRootWindow = load(&xlib, b"XDefaultRootWindow\0")?;
            let default_screen: FnDefaultScreen = load(&xlib, b"XDefaultScreen\0")?;
            Ok(Self {
                screen: default_screen(display),
                root: default_root_window(display),
                open_display,
                default_root_window,
                query_tree: load(&xlib, b"XQueryTree\0")?,
                fetch_name: load(&xlib, b"XFetchName\0")?,
                free: load(&xlib, b"XFree\0")?,
                intern_atom: load(&xlib, b"XInternAtom\0")?,
                get_window_property: load(&xlib, b"XGetWindowProperty\0")?,
                get_window_attributes: load(&xlib, b"XGetWindowAttributes\0")?,
                set_input_focus: load(&xlib, b"XSetInputFocus\0")?,
                raise_window: load(&xlib, b"XRaiseWindow\0")?,
                move_resize_window: load(&xlib, b"XMoveResizeWindow\0")?,
                flush: load(&xlib, b"XFlush\0")?,
                sync: load(&xlib, b"XSync\0")?,
                keysym_to_keycode: load(&xlib, b"XKeysymToKeycode\0")?,
                test_key: load(&xtst, b"XTestFakeKeyEvent\0")?,
                test_motion: load(&xtst, b"XTestFakeMotionEvent\0")?,
                test_button: load(&xtst, b"XTestFakeButtonEvent\0")?,
                display,
                _xlib: xlib,
                _xtst: xtst,
            })
        }
    }

    pub fn screen(&self) -> c_int {
        self.screen
    }

    pub fn root(&self) -> c_ulong {
        self.root
    }

    fn children(&self, window: c_ulong) -> Vec<c_ulong> {
        let mut root = 0;
        let mut parent = 0;
        let mut children: *mut c_ulong = std::ptr::null_mut();
        let mut count: c_uint = 0;
        // SAFETY: the out pointers are valid for the duration of the call and
        // the returned child array is released with XFree.
        let status = unsafe {
            (self.query_tree)(
                self.display,
                window,
                &mut root,
                &mut parent,
                &mut children,
                &mut count,
            )
        };
        if status == 0 {
            return Vec::new();
        }
        let result = if children.is_null() {
            Vec::new()
        } else {
            // SAFETY: XQueryTree reports `count` XIDs in a malloc'd array.
            let slice = unsafe { slice::from_raw_parts(children, count as usize) };
            let result = slice.to_vec();
            unsafe { (self.free)(children as *mut c_void) };
            result
        };
        result
    }

    fn name(&self, window: c_ulong) -> Option<String> {
        let mut ptr: *mut c_char = std::ptr::null_mut();
        // SAFETY: XFetchName allocates a NUL-terminated string or leaves the
        // pointer null; both are checked before reading.
        let ok = unsafe { (self.fetch_name)(self.display, window, &mut ptr) };
        if ok == 0 || ptr.is_null() {
            return None;
        }
        // SAFETY: a non-null result is a NUL-terminated string.
        let name = unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.free)(ptr as *mut c_void) };
        Some(name)
    }

    /// `_NET_WM_PID` of a window, if it has one.
    pub fn window_pid(&self, window: c_ulong) -> Option<u32> {
        let atom_name = CString::new("_NET_WM_PID").ok()?;
        // SAFETY: atom name is a valid C string; only its interned id is read.
        let atom = unsafe { (self.intern_atom)(self.display, atom_name.as_ptr(), 0) };
        let mut actual_type: c_ulong = 0;
        let mut format: c_int = 0;
        let mut count: c_ulong = 0;
        let mut remaining: c_ulong = 0;
        let mut data: *mut c_void = std::ptr::null_mut();
        // SAFETY: all out pointers are valid; `data` is released below.
        let status = unsafe {
            (self.get_window_property)(
                self.display,
                window,
                atom,
                0,
                1,
                0,
                XA_CARDINAL,
                &mut actual_type,
                &mut format,
                &mut count,
                &mut remaining,
                &mut data,
            )
        };
        if status != 0 || data.is_null() || count == 0 || format != 32 {
            return None;
        }
        // SAFETY: format 32 values are returned as one C long each.
        let value = unsafe { *(data as *const c_ulong) } as u32;
        unsafe { (self.free)(data) };
        Some(value)
    }

    /// Depth-first search for the first window owned by `pid`.
    pub fn find_pid(&self, pid: u32) -> Option<c_ulong> {
        let mut stack = vec![self.root];
        let mut seen = 0;
        while let Some(window) = stack.pop() {
            seen += 1;
            if seen > 4000 {
                break;
            }
            if self.window_pid(window) == Some(pid) {
                return Some(window);
            }
            stack.extend(self.children(window));
        }
        None
    }

    /// Window rectangles that are direct children of the root, for diagnostics.
    pub fn top_level_windows(&self) -> Vec<(c_ulong, String)> {
        self.children(self.root)
            .into_iter()
            .map(|window| (window, self.name(window).unwrap_or_default()))
            .collect()
    }

    /// `(x, y, width, height)` of the window's client area.
    pub fn geometry(&self, window: c_ulong) -> Result<(i32, i32, u32, u32)> {
        let mut attributes = [0u8; 512];
        // SAFETY: XWindowAttributes is at least 512 bytes on every Xlib; the
        // first four members are x, y, width and height.
        let status = unsafe {
            (self.get_window_attributes)(self.display, window, attributes.as_mut_ptr() as *mut c_void)
        };
        if status == 0 {
            return Err("XGetWindowAttributes failed".to_owned());
        }
        // SAFETY: the leading members are four C ints.
        let ints = unsafe { slice::from_raw_parts(attributes.as_ptr() as *const c_int, 4) };
        Ok((
            ints[0],
            ints[1],
            ints[2].max(0) as u32,
            ints[3].max(0) as u32,
        ))
    }

    pub fn resize(&self, window: c_ulong, width: u32, height: u32) {
        // SAFETY: plain Xlib call with a valid display and window.
        unsafe {
            (self.move_resize_window)(self.display, window, 0, 0, width, height);
            (self.sync)(self.display, 0);
        }
    }

    pub fn focus(&self, window: c_ulong) {
        // SAFETY: plain Xlib calls with a valid display and window.
        unsafe {
            (self.raise_window)(self.display, window);
            (self.set_input_focus)(self.display, window, REVERT_TO_POINTER_ROOT, CURRENT_TIME);
            (self.flush)(self.display);
        }
    }

    pub fn move_pointer(&self, x: i32, y: i32) {
        // SAFETY: the motion event is queued on the display and flushed.
        unsafe {
            (self.test_motion)(self.display, self.screen, x, y, 0);
            (self.flush)(self.display);
        }
    }

    pub fn click(&self, x: i32, y: i32) {
        self.move_pointer(x, y);
        std::thread::sleep(Duration::from_millis(60));
        // SAFETY: queued press/release of button 1.
        unsafe {
            (self.test_button)(self.display, 1, 1, 0);
            (self.flush)(self.display);
            std::thread::sleep(Duration::from_millis(40));
            (self.test_button)(self.display, 1, 0, 0);
            (self.flush)(self.display);
        }
    }

    pub fn key(&self, keysym: c_ulong) {
        // SAFETY: keycode lookup and a queued press/release pair.
        unsafe {
            let code = (self.keysym_to_keycode)(self.display, keysym);
            if code == 0 {
                return;
            }
            (self.test_key)(self.display, code as c_uint, 1, 0);
            (self.flush)(self.display);
            std::thread::sleep(Duration::from_millis(40));
            (self.test_key)(self.display, code as c_uint, 0, 0);
            (self.flush)(self.display);
        }
    }

    /// Move the pointer to a point in the window's client area.
    pub fn click_in_window(&self, window: c_ulong, x: i32, y: i32) -> Result<()> {
        let (ox, oy, _, _) = self.geometry(window)?;
        self.click(ox + x, oy + y);
        Ok(())
    }

    pub fn move_in_window(&self, window: c_ulong, x: i32, y: i32) -> Result<()> {
        let (ox, oy, _, _) = self.geometry(window)?;
        self.move_pointer(ox + x, oy + y);
        Ok(())
    }
}

// The connection is intentionally never closed: the harness has one display
// for the whole run and the process exits right after it.
impl Drop for X11 {
    fn drop(&mut self) {
        let _ = (self.display, self.root, self.open_display, self.default_root_window);
    }
}
