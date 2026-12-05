//! 2D GUI layer: scaling, widgets and screens.

pub mod background;
pub mod config;
pub mod debug;
pub mod loading;
pub mod menu;
pub mod packscreen;
pub mod panorama;
pub mod title;
pub mod tooltip;
pub mod widget;
pub mod worlds;

/// Vanilla GUI scale and the resulting scaled (GUI) resolution.
#[derive(Clone, Copy, Debug)]
pub struct Ui {
    pub scale: i32,
    pub width: i32,
    pub height: i32,
}

impl Ui {
    pub fn new(framebuffer_width: u32, framebuffer_height: u32, preference: i32) -> Self {
        let scale = gui_scale(framebuffer_width, framebuffer_height, preference);
        // `Window.calculateScale` uses integer division, not rounding: the
        // leftover framebuffer pixels are not part of the GUI. Rounding up
        // shifted the centred title and every right-hand column by one GUI
        // pixel whenever the window was not an exact multiple of the scale.
        let width = (framebuffer_width as i32 / scale).max(1);
        let height = (framebuffer_height as i32 / scale).max(1);
        Self {
            scale,
            width,
            height,
        }
    }
}

/// `MinecraftClient.calculateScale`: auto scale is the largest integer that
/// keeps at least 320x240 GUI pixels visible. An explicit preference is
/// clamped to that maximum, exactly like vanilla, so a large forced scale
/// never produces a GUI that does not fit on screen.
pub fn gui_scale(framebuffer_width: u32, framebuffer_height: u32, preference: i32) -> i32 {
    let width = framebuffer_width as i32;
    let height = framebuffer_height as i32;
    let limit = if preference > 0 {
        preference
    } else {
        i32::MAX
    };
    let mut scale = 1;
    while scale != limit
        && width / (scale + 1) >= 320
        && height / (scale + 1) >= 240
    {
        scale += 1;
    }
    scale
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn center_x(&self) -> i32 {
        self.x + self.w / 2
    }
}
