//! Off-thread presentation for the software backend.
//!
//! `softbuffer::Buffer::present` hands a finished frame to the display server
//! and blocks there until the server (and, behind one, the compositor) has
//! taken it; the canvas-to-surface copy of the whole window runs on the loop
//! as well. Neither is work the next frame needs, so finished pixels go to
//! this worker instead of being pushed from the frame loop, which keeps
//! rasterising into its own buffer meanwhile.
//!
//! Buffers rotate and never overlap. The frame loop rasterises into one, the
//! worker holds at most one waiting and one on its way to the display server,
//! and a buffer is only handed back after `present` released it. The
//! compositor therefore never reads memory the loop is writing.
//!
//! Frames coalesce in the waiting slot: if the loop finishes a newer frame
//! while an older one is still queued, the older frame is dropped and its
//! buffer recycled on the spot, so the display always shows the freshest frame
//! and the loop is never made to wait for frames nobody will see.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use softbuffer::{Context, Surface};
use winit::window::Window;

/// Buffers kept alive at once: one being rasterised by the frame loop, one in
/// the waiting slot and one on its way to the display server.
const BUFFERS: usize = 3;

struct Frame {
    pixels: Vec<u32>,
    width: u32,
    height: u32,
}

struct Slot {
    pending: Option<Frame>,
    exit: bool,
}

struct Shared {
    slot: Mutex<Slot>,
    ready: Condvar,
    stop: AtomicBool,
}

type SoftSurface = Surface<Arc<Window>, Arc<Window>>;

pub struct PresentWorker {
    shared: Arc<Shared>,
    recycled: Receiver<Vec<u32>>,
    handle: Option<JoinHandle<()>>,
    /// Buffers the display server has released, ready to rasterise into.
    free: Vec<Vec<u32>>,
    /// Buffers that are queued or on their way to the display server; the
    /// frame loop must not write into them.
    in_flight: usize,
}

/// A surface on its way to the presenter thread.
///
/// `softbuffer::Surface` is not `Send` because of the windowing handles it
/// carries, but this one is built before the thread starts and is only touched
/// by that thread afterwards. softbuffer's Core Graphics backend is written for
/// exactly that split: the surface has to be created on the main thread, and
/// `present` sets the layer's contents inside a `CATransaction` so it can run
/// on another thread (`SendCALayer` in softbuffer).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct SurfaceHandoff(SoftSurface);

// SAFETY: exactly one owner; it is handed to the presenter thread once, before
// that thread uses it, and never crosses threads again.
unsafe impl Send for SurfaceHandoff {}

impl PresentWorker {
    /// Start the worker and wait for it to own a working surface. Creating it
    /// on the worker thread keeps every softbuffer object on the thread that
    /// uses it, except where the platform demands the main thread (see
    /// [`prebuild`]); a display server that refuses the surface still fails
    /// backend creation here, so `Renderer` can fall back instead of opening a
    /// window that never updates.
    pub fn new(window: Arc<Window>, width: u32, height: u32) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot {
                pending: None,
                exit: false,
            }),
            ready: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let (recycle_tx, recycled) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker = shared.clone();
        let prebuilt = prebuild(&window)?;
        let handle = thread::Builder::new()
            .name("present".to_owned())
            .spawn(move || run(window, width, height, worker, recycle_tx, ready_tx, prebuilt))
            .map_err(|err| format!("present thread: {err}"))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                shared,
                recycled,
                handle: Some(handle),
                free: Vec::with_capacity(BUFFERS),
                in_flight: 0,
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("present thread stopped before the surface was ready".to_owned())
            }
        }
    }

    /// A pixel buffer sized for `width * height` to rasterise the next frame
    /// into. A released buffer is reused first; a new one is only allocated
    /// while fewer than [`BUFFERS`] exist, so memory stays bounded.
    pub fn buffer(&mut self, width: u32, height: u32) -> Vec<u32> {
        let len = width.max(1) as usize * height.max(1) as usize;
        self.collect();
        if let Some(mut pixels) = self.free.pop() {
            pixels.resize(len, 0);
            return pixels;
        }
        if self.in_flight < BUFFERS {
            self.in_flight += 1;
            return vec![0; len];
        }
        // Every buffer is queued or being pushed. The worker releases one as
        // soon as it presents (a queued frame it has not started is dropped by
        // the next submit), so this waits for a refresh at most.
        while let Ok(mut pixels) = self.recycled.recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            pixels.resize(len, 0);
            return pixels;
        }
        vec![0; len]
    }

    /// Hand a finished frame to the display server without waiting for it. A
    /// frame still waiting in the slot is dropped: the display can only show
    /// the newest one anyway.
    pub fn submit(&mut self, pixels: Vec<u32>, width: u32, height: u32) {
        let frame = Frame {
            pixels,
            width,
            height,
        };
        let replaced = {
            let mut slot = self.shared.slot.lock().expect("present slot");
            let replaced = slot.pending.replace(frame);
            self.shared.ready.notify_one();
            replaced
        };
        match replaced {
            Some(old) => self.free.push(old.pixels),
            None => self.in_flight += 1,
        }
    }

    /// Wait until everything submitted has been presented, so the window shows
    /// the newest frame. Used when the renderer stops and the surface is about
    /// to be dropped.
    pub fn finish(&mut self) {
        self.collect();
        while self.in_flight > 0 {
            match self.recycled.recv() {
                Ok(pixels) => {
                    self.in_flight -= 1;
                    self.free.push(pixels);
                }
                Err(_) => {
                    self.in_flight = 0;
                }
            }
        }
    }

    fn collect(&mut self) {
        loop {
            match self.recycled.try_recv() {
                Ok(pixels) => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    self.free.push(pixels);
                }
                Err(_) => return,
            }
        }
    }
}

impl Drop for PresentWorker {
    fn drop(&mut self) {
        {
            let mut slot = self.shared.slot.lock().expect("present slot");
            slot.exit = true;
            drop(slot);
            self.shared.ready.notify_one();
        }
        self.shared.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Build the surface on the calling thread.
fn create_surface(window: &Arc<Window>) -> Result<SoftSurface, String> {
    let context = Context::new(window.clone()).map_err(|err| format!("present context: {err}"))?;
    Surface::new(&context, window.clone()).map_err(|err| format!("present surface: {err}"))
}

/// Create the surface before the presenter thread starts when the platform
/// insists on it. macOS's Core Graphics backend takes the window's `NSView`
/// when the surface is built, and AppKit only allows that from the main thread
/// ("can only access Core Graphics handles from the main thread" otherwise).
/// Blocking the main thread for the moment that takes is harmless: the window
/// stays open and the presenter thread only inherits a finished surface.
fn prebuild(window: &Arc<Window>) -> Result<Option<SurfaceHandoff>, String> {
    #[cfg(target_os = "macos")]
    {
        sync_view_scale(window);
        let mut surface = create_surface(window)?;
        warn_on_layer_scale(window, &mut surface);
        Ok(Some(SurfaceHandoff(surface)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Ok(None)
    }
}

/// Point the view's layer at the window's backing scale before softbuffer adds
/// its own layer to it.
///
/// softbuffer's Core Graphics backend sizes that layer from the view layer's
/// `contentsScale` when the surface is built, and our frame is in physical
/// pixels. A surface built before AppKit applied the window's scale therefore
/// maps one buffer pixel to one point: on a 2x display the frame is drawn at
/// double size with three quarters of it outside the window. Setting the scale
/// here is what AppKit does when the view is first displayed, only earlier.
#[cfg(target_os = "macos")]
fn sync_view_scale(window: &Arc<Window>) {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: `ns_view` is this window's live view, and winit only hands out the
    // handle on the main thread, which is where `PresentWorker::new` runs.
    // `setWantsLayer:`, `layer` and `setContentsScale:` are plain AppKit and
    // CALayer accessors; the layer may legitimately be missing (nil), which is
    // why it is checked before use.
    unsafe {
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        let _: () = msg_send![view, setWantsLayer: Bool::YES];
        let layer: *mut AnyObject = msg_send![view, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setContentsScale: window.scale_factor()];
        }
    }
}

/// Report the case [`sync_view_scale`] cannot fix: the layer softbuffer built
/// expects a different pixel size than the window reports, so the frame would
/// be drawn at the wrong scale. Silent when they agree, which is the norm.
#[cfg(target_os = "macos")]
fn warn_on_layer_scale(window: &Arc<Window>, surface: &mut SoftSurface) {
    let Ok(buffer) = surface.buffer_mut() else {
        return;
    };
    let size = window.inner_size();
    let layer = (buffer.width().get(), buffer.height().get());
    if layer != (size.width, size.height) {
        eprintln!(
            "[software] core graphics layer is {}x{}, window is {}x{}",
            layer.0, layer.1, size.width, size.height
        );
    }
}

fn run(
    window: Arc<Window>,
    width: u32,
    height: u32,
    shared: Arc<Shared>,
    recycled: mpsc::Sender<Vec<u32>>,
    ready: mpsc::Sender<Result<(), String>>,
    prebuilt: Option<SurfaceHandoff>,
) {
    let mut surface = match prebuilt {
        Some(SurfaceHandoff(surface)) => surface,
        None => match create_surface(&window) {
            Ok(surface) => surface,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        },
    };
    let mut size = (width.max(1), height.max(1));
    resize(&mut surface, size);
    if ready.send(Ok(())).is_err() {
        return;
    }

    loop {
        let frame = {
            let mut slot = shared.slot.lock().expect("present slot");
            while slot.pending.is_none() && !slot.exit {
                slot = shared.ready.wait(slot).expect("present slot");
            }
            match slot.pending.take() {
                Some(frame) => frame,
                // Exit with nothing queued: the last frame is already shown.
                None => return,
            }
        };
        push(&mut surface, &mut size, &frame.pixels, frame.width, frame.height);
        let _ = recycled.send(frame.pixels);
    }
}

fn resize(surface: &mut SoftSurface, size: (u32, u32)) {
    if let (Some(width), Some(height)) = (NonZeroU32::new(size.0), NonZeroU32::new(size.1)) {
        let _ = surface.resize(width, height);
    }
}

fn push(
    surface: &mut SoftSurface,
    size: &mut (u32, u32),
    pixels: &[u32],
    width: u32,
    height: u32,
) {
    let target = (width.max(1), height.max(1));
    if *size != target {
        *size = target;
        resize(surface, target);
    }
    let Ok(mut buffer) = surface.buffer_mut() else {
        return;
    };
    // softbuffer wants 0x00RRGGBB; the canvas is opaque 0xAARRGGBB.
    let count = buffer.len().min(pixels.len());
    for index in 0..count {
        buffer[index] = pixels[index] & 0x00FF_FFFF;
    }
    let _ = buffer.present();
}

#[cfg(test)]
mod tests {
    use super::BUFFERS;

    /// The rotation policy without a window or a thread: buffers are handed
    /// out within the cap, and a submit either fills the free slot or replaces
    /// the queued frame, whose buffer is immediately reusable.
    #[derive(Default)]
    struct Rotation {
        free: Vec<Vec<u32>>,
        slot: Option<Vec<u32>>,
        pushed: Option<Vec<u32>>,
        allocated: usize,
    }

    impl Rotation {
        fn total(&self) -> usize {
            self.free.len() + usize::from(self.slot.is_some()) + usize::from(self.pushed.is_some())
        }

        fn buffer(&mut self) -> Vec<u32> {
            if let Some(pixels) = self.free.pop() {
                return pixels;
            }
            assert!(
                self.total() < BUFFERS,
                "the loop ran out of buffers: {BUFFERS} exist and all are busy"
            );
            self.allocated += 1;
            vec![0; 4]
        }

        fn submit(&mut self, pixels: Vec<u32>) {
            if let Some(old) = self.slot.replace(pixels) {
                self.free.push(old);
            }
        }

        /// The display server picks the queued frame up and finishes it.
        fn present(&mut self) {
            if self.pushed.is_none() {
                self.pushed = self.slot.take();
            }
            if let Some(done) = self.pushed.take() {
                self.free.push(done);
            }
        }
    }

    /// A loop that renders far faster than the display presents must keep
    /// going: buffers rotate, and a replaced frame gives its buffer back.
    #[test]
    fn a_fast_loop_reuses_buffers_instead_of_blocking() {
        let mut rotation = Rotation::default();
        for step in 0..64 {
            let pixels = rotation.buffer();
            rotation.submit(pixels);
            // One presentation per five loop iterations: the display is the
            // slow side, exactly like a 60 Hz compositor under a 300 fps loop.
            if step % 5 == 4 {
                rotation.present();
            }
        }
        assert!(
            rotation.allocated <= BUFFERS,
            "allocated {} buffers, cap is {BUFFERS}",
            rotation.allocated
        );
        assert!(rotation.total() <= BUFFERS);
    }

    /// The frame that is waiting to be presented is the one the compositor
    /// ends up showing; the loop never writes into it while it waits.
    #[test]
    fn the_waiting_slot_only_ever_holds_newer_frames() {
        let mut rotation = Rotation::default();
        let first = rotation.buffer();
        rotation.submit(first);
        let second = rotation.buffer();
        rotation.submit(second);
        // The second frame replaced the first in the slot; the compositor now
        // presents that newest one, not the stale one.
        assert!(rotation.slot.as_ref().is_some_and(|slot| slot.len() == 4));
        rotation.present();
        assert!(rotation.slot.is_none());
        assert_eq!(rotation.free.len(), 2);
    }
}
