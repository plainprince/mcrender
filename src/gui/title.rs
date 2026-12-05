//! Title screen, following 26.3's `TitleScreen`/`LogoRenderer`/
//! `SplashTextRenderer` geometry:
//!
//! * `j = height / 4 + 48`, buttons are 200x20 at `j`, `j+24`, `j+48`
//! * a centred row of three 20x20 icon buttons (friends, language,
//!   accessibility) at `j+72`, 4 px apart
//! * options / quit are 98x20 at `j+96`
//! * logo: 256x44 at `(width/2 - 128, 30)`, edition overlay at `(width/2 - 64, 67)`
//! * splash text: centred at `(width/2 + 123, 69)`, rotated -20 degrees
//! * version bottom-left at (2, height-10), copyright bottom-right

use std::f64::consts::TAU;
use std::sync::Arc;

use crate::assets::{Assets, Texture};
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{self, ButtonState};
use crate::gui::{Rect, Ui};

/// Tab order of the title widgets, matching the order `init` adds them.
const FOCUS_ORDER: [Action; 8] = [
    Action::Singleplayer,
    Action::Multiplayer,
    Action::Realms,
    Action::Options,
    Action::Quit,
    Action::Friends,
    Action::Language,
    Action::Accessibility,
];

pub const NAME: &str = "Minecraft: Rust Edition";
pub const VERSION: &str = concat!("Alpha ", env!("CARGO_PKG_VERSION"));
pub const COPYRIGHT: &str = "Copyright plainprince. GPLv3 license";

const WHITE: u32 = 0xFFFF_FFFF;
const BUTTON_WIDTH: i32 = 200;
const BUTTON_HEIGHT: i32 = 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Singleplayer,
    Multiplayer,
    Realms,
    Options,
    Quit,
    /// 26.3's friends list; the renderer has no online friends yet.
    Friends,
    Language,
    Accessibility,
    Credits,
}

pub struct Layout {
    pub singleplayer: Rect,
    pub multiplayer: Rect,
    pub realms: Rect,
    pub options: Rect,
    pub quit: Rect,
    pub friends: Rect,
    pub language: Rect,
    pub accessibility: Rect,
    pub copyright: Rect,
}

impl Layout {
    pub fn new(ui: Ui, assets: &Assets) -> Self {
        let center = ui.width / 2;
        let top = ui.height / 4 + 48;
        let copyright_width = assets.font.width(COPYRIGHT);
        let version_width = assets.font.width(&format!("{NAME} {VERSION}"));
        // At large GUI scales the branded version line and the longer GPL
        // notice no longer fit side by side; lift the notice one line instead
        // of letting the two strings overlap.
        let copyright_y = if 2 + version_width + copyright_width + 2 > ui.width {
            ui.height - 20
        } else {
            ui.height - 10
        };
        Self {
            singleplayer: Rect::new(center - 100, top, BUTTON_WIDTH, BUTTON_HEIGHT),
            multiplayer: Rect::new(center - 100, top + 24, BUTTON_WIDTH, BUTTON_HEIGHT),
            realms: Rect::new(center - 100, top + 48, BUTTON_WIDTH, BUTTON_HEIGHT),
            options: Rect::new(center - 100, top + 96, 98, BUTTON_HEIGHT),
            quit: Rect::new(center + 2, top + 96, 98, BUTTON_HEIGHT),
            // Three 20x20 buttons, 4 px apart, centred above Options/Quit.
            // `TitleScreen.init` returns the last menu button's y (j + 48),
            // adds 24 for this row and another 24 for Options/Quit.
            friends: Rect::new(center - 34, top + 72, 20, 20),
            language: Rect::new(center - 10, top + 72, 20, 20),
            accessibility: Rect::new(center + 14, top + 72, 20, 20),
            copyright: Rect::new(
                ui.width - copyright_width - 2,
                copyright_y,
                copyright_width,
                10,
            ),
        }
    }

    fn entries(&self, assets: &Assets) -> [(Rect, Action, String); 5] {
        [
            (
                self.singleplayer,
                Action::Singleplayer,
                assets.text("menu.singleplayer"),
            ),
            (
                self.multiplayer,
                Action::Multiplayer,
                assets.text("menu.multiplayer"),
            ),
            (self.realms, Action::Realms, assets.text("menu.online")),
            (self.options, Action::Options, assets.text("menu.options")),
            (self.quit, Action::Quit, assets.text("menu.quit")),
        ]
    }
}

pub struct TitleScreen {
    splash: String,
    elapsed_ms: f64,
    panorama: Panorama,
    /// Widget that was clicked last. Vanilla keeps the focused widget's
    /// highlight on until focus moves elsewhere.
    focus: Option<Action>,
}

impl TitleScreen {
    pub fn new(faces: Arc<PanoramaFaces>) -> Self {
        let panorama = Panorama::new(faces);
        Self {
            splash: String::new(),
            elapsed_ms: 0.0,
            panorama,
            focus: None,
        }
    }

    pub fn set_splash(&mut self, splashes: &[String], index: Option<usize>) {
        let index = index
            .map(|i| i % splashes.len().max(1))
            .unwrap_or_else(|| random_index(splashes.len()));
        self.splash = splashes.get(index).cloned().unwrap_or_default();
    }

    pub fn splash(&self) -> &str {
        &self.splash
    }

    /// Current panorama rotation, used to render the blurred menu backdrop.
    pub fn panorama(&self) -> &Panorama {
        &self.panorama
    }

    pub fn update(&mut self, dt_seconds: f64) {
        self.elapsed_ms += dt_seconds * 1000.0;
        self.panorama.update(dt_seconds);
    }

    pub fn set_time(&mut self, seconds: f64) {
        self.elapsed_ms = seconds * 1000.0;
        self.panorama.set_time(seconds);
    }

    /// Whether the pointer is over a clickable title-screen element. Used for
    /// the window cursor without moving keyboard focus.
    pub fn hovered(&self, assets: &Assets, ui: Ui, mouse: (i32, i32)) -> bool {
        hovered_action(&Layout::new(ui, assets), assets, mouse).is_some()
    }

    pub fn hit(&mut self, assets: &Assets, ui: Ui, mouse: (i32, i32)) -> Option<Action> {
        let layout = Layout::new(ui, assets);
        let action = hovered_action(&layout, assets, mouse);
        // Clicking empty space leaves the last-used button highlighted.
        if let Some(action) = action {
            self.focus = Some(action);
        }
        action
    }

    /// Forget the last-used widget. Opening a menu clears it so the button
    /// that opened the screen is not still outlined when the player returns.
    pub fn clear_focus(&mut self) {
        self.focus = None;
    }

    /// Tab / Shift+Tab. The order is the one `init` adds the widgets in.
    pub fn focus_next(&mut self, forward: bool) {
        let current = self
            .focus
            .and_then(|action| FOCUS_ORDER.iter().position(|entry| *entry == action));
        let next = match current {
            Some(index) if forward => (index + 1) % FOCUS_ORDER.len(),
            Some(index) => (index + FOCUS_ORDER.len() - 1) % FOCUS_ORDER.len(),
            None if forward => 0,
            None => FOCUS_ORDER.len() - 1,
        };
        self.focus = Some(FOCUS_ORDER[next]);
    }

    /// Enter / Space. With no focus yet, vanilla-style traversal starts at the
    /// first widget.
    pub fn activate_focus(&mut self) -> Option<Action> {
        let action = self.focus.unwrap_or(FOCUS_ORDER[0]);
        self.focus = Some(action);
        Some(action)
    }

    /// Panorama configuration from `options.txt`.
    pub fn set_speed(&mut self, speed: f32) {
        self.panorama.set_speed(speed);
    }

    pub fn set_faces(&mut self, faces: Arc<PanoramaFaces>) {
        self.panorama.set_faces(faces);
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        assets: &Assets,
        ui: Ui,
        mouse: (i32, i32),
        fov_degrees: f32,
        splash_visible: bool,
        monochrome: bool,
    ) {
        let center = ui.width / 2;
        {
            let mut painter = Painter::new(frame);
            painter.panorama(
                self.panorama.faces.clone(),
                self.panorama.yaw_degrees,
                1.0,
                fov_degrees,
            );
            let layout = Layout::new(ui, assets);
            let hovered = hovered_action(&layout, assets, mouse);
            let focused = |action: Action| self.focus == Some(action);

            // Logo and "Java Edition" badge. Both textures carry `blur: true`
            // in their .mcmeta, so they use linear filtering. "Monochrome
            // Logo" drops their colour first, like the accessibility option
            // does to vanilla's logo art.
            let logo = if monochrome {
                greyscale(&assets.logo)
            } else {
                assets.logo.clone()
            };
            let edition = if monochrome {
                greyscale(&assets.edition)
            } else {
                assets.edition.clone()
            };
            painter.rect(
                &logo,
                Rect::new(center - 128, 30, 256, 44),
                [0.0, 0.0, 1024.0, 176.0],
                WHITE,
                Filter::Linear,
            );
            painter.rect(
                &edition,
                Rect::new(center - 64, 67, 128, 14),
                [0.0, 0.0, 512.0, 56.0],
                WHITE,
                Filter::Linear,
            );

            if splash_visible {
                self.draw_splash(&mut painter, assets, ui);
            }

            assets.font.draw(
                &mut painter,
                &format!("{NAME} {VERSION}"),
                2,
                ui.height - 10,
                WHITE,
                true,
            );

            let copyright_hovered =
                hovered == Some(Action::Credits) || self.focus == Some(Action::Credits);
            assets.font.draw(
                &mut painter,
                COPYRIGHT,
                layout.copyright.x,
                layout.copyright.y,
                WHITE,
                true,
            );
            if copyright_hovered {
                painter.fill(
                    &assets.white,
                    Rect::new(layout.copyright.x, layout.copyright.y + 9, layout.copyright.w, 1),
                    WHITE,
                );
            }

            // Widgets, in vanilla insertion order.
            for (rect, action, label) in layout.entries(assets) {
                let state = state_for(rect, mouse, focused(action));
                widget::button(&mut painter, assets, rect, &label, state);
            }
            // `RealmsNotifications`' indicator on the Realms button: the
            // game's own `icon/trial_available` sprite — an 8x8 purple diamond
            // with a travelling shine, six frames of 8x8 stacked in the file —
            // drawn at the button's right edge. 26.3 only shows the indicators
            // while a live Realms connection reports news; this build has no
            // Realms at all, so the diamond is always on.
            let frame = realms_diamond_frame(self.elapsed_ms);
            painter.rect(
                &assets.trial_available,
                Rect::new(
                    layout.realms.x + layout.realms.w - 13,
                    layout.realms.y + 6,
                    REALMS_DIAMOND_PX,
                    REALMS_DIAMOND_PX,
                ),
                [
                    0.0,
                    (frame * REALMS_DIAMOND_PX as usize) as f32,
                    REALMS_DIAMOND_PX as f32,
                    REALMS_DIAMOND_PX as f32,
                ],
                WHITE,
                Filter::Nearest,
            );
            widget::sprite_icon_button(
                &mut painter,
                assets,
                layout.friends,
                &assets.icon_friends,
                state_for(layout.friends, mouse, focused(Action::Friends)),
            );
            widget::sprite_icon_button(
                &mut painter,
                assets,
                layout.language,
                &assets.icon_language,
                state_for(layout.language, mouse, focused(Action::Language)),
            );
            widget::sprite_icon_button(
                &mut painter,
                assets,
                layout.accessibility,
                &assets.icon_accessibility,
                state_for(
                    layout.accessibility,
                    mouse,
                    focused(Action::Accessibility),
                ),
            );
            // `FriendsButton` and `CommonButtons` give the three icon buttons a
            // tooltip in 26.3; drawn last so the box sits above the buttons.
            for (rect, key) in [
                (layout.friends, "gui.friends.open.tooltip"),
                (layout.language, "options.language.tooltip"),
                (layout.accessibility, "options.accessibility.tooltip"),
            ] {
                let Some(text) = assets.tooltip(key) else {
                    continue;
                };
                if !rect.contains(mouse.0, mouse.1) {
                    continue;
                }
                let placed = crate::gui::tooltip::layout(
                    &assets.font,
                    &text,
                    (ui.width, ui.height),
                    mouse,
                    rect,
                );
                crate::gui::tooltip::draw(&mut painter, assets, &placed);
            }
        }
    }

    fn draw_splash(&self, painter: &mut Painter, assets: &Assets, ui: Ui) {
        let text_width = assets.font.width(&self.splash);
        let phase = (self.elapsed_ms % 1000.0) / 1000.0 * TAU;
        let breathe = 1.8 - (phase.sin().abs() as f32) * 0.1;
        let breathe = breathe * 100.0 / (text_width as f32 + 32.0);
        assets.font.draw_rotated(
            painter,
            &self.splash,
            (ui.width / 2 + 123) as f32,
            69.0,
            -20.0f32.to_radians(),
            breathe,
            0xFFFF_FF00,
            true,
        );
    }
}

/// `icon/trial_available.png` is six 8x8 frames of the Realms diamond stacked
/// in one file; its `.mcmeta` holds the first frame for 10 ticks (500 ms) and
/// then steps through the other five every 2 ticks (100 ms).
const REALMS_DIAMOND_PX: i32 = 8;

fn realms_diamond_frame(elapsed_ms: f64) -> usize {
    let cycle = (elapsed_ms.rem_euclid(1000.0)) as i32;
    if cycle < 500 {
        0
    } else {
        1 + ((cycle - 500) / 100) as usize
    }
}

/// Greyscale copy of a texture, cached per source so "Monochrome Logo" costs
/// one conversion per pack reload rather than one per frame.
fn greyscale(source: &Arc<Texture>) -> Arc<Texture> {
    thread_local! {
        static CACHE: std::cell::RefCell<Vec<(u64, Arc<Texture>)>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, texture)) = cache.iter().find(|(id, _)| *id == source.id) {
            return texture.clone();
        }
        let data = source
            .data
            .iter()
            .map(|word| {
                let alpha = word & 0xFF00_0000;
                let red = (word >> 16) & 0xFF;
                let green = (word >> 8) & 0xFF;
                let blue = word & 0xFF;
                // ITU-R BT.601 luma, the weights vanilla's grayscale pass uses.
                let luma = (2126 * red + 7152 * green + 722 * blue) / 10000;
                alpha | (luma << 16) | (luma << 8) | luma
            })
            .collect();
        let texture = Arc::new(Texture::new(source.width, source.height, data));
        cache.push((source.id, texture.clone()));
        texture
    })
}

fn state_for(rect: Rect, mouse: (i32, i32), focused: bool) -> ButtonState {
    if rect.contains(mouse.0, mouse.1) || focused {
        ButtonState::Hovered
    } else {
        ButtonState::Normal
    }
}

/// Widget under the pointer. Used both for clicks and to make hover take
/// priority over the last-clicked highlight, so only one control is outlined.
fn hovered_action(layout: &Layout, assets: &Assets, mouse: (i32, i32)) -> Option<Action> {
    if layout.copyright.contains(mouse.0, mouse.1) {
        Some(Action::Credits)
    } else if let Some((_, action, _)) = layout
        .entries(assets)
        .into_iter()
        .find(|(rect, _, _)| rect.contains(mouse.0, mouse.1))
    {
        Some(action)
    } else if layout.friends.contains(mouse.0, mouse.1) {
        Some(Action::Friends)
    } else if layout.language.contains(mouse.0, mouse.1) {
        Some(Action::Language)
    } else if layout.accessibility.contains(mouse.0, mouse.1) {
        Some(Action::Accessibility)
    } else {
        None
    }
}

fn random_index(len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // Cheap deterministic mix; no RNG dependency needed for one pick.
    let mut x = nanos as u64 ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    (x % len as u64) as usize
}
