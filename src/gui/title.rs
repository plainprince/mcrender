//! Minecraft 1.20.1 title screen.
//!
//! Geometry is taken from the decompiled `TitleScreen`/`LogoRenderer`/
//! `SplashTextRenderer` classes:
//!
//! * `j = height / 4 + 48`, buttons are 200x20 at `j`, `j+24`, `j+48`
//! * options / quit are 98x20 at `j+84`, with 20x20 icon buttons on either side
//! * logo: 256x44 at `(width/2 - 128, 30)`, edition overlay at `(width/2 - 64, 67)`
//! * splash text: centred at `(width/2 + 123, 69)`, rotated -20 degrees
//! * version bottom-left at (2, height-10), copyright bottom-right

use std::f64::consts::TAU;
use std::sync::Arc;

use crate::assets::Assets;
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{self, ButtonState};
use crate::gui::{Rect, Ui};

/// Tab order of the title widgets, matching the order `init` adds them.
const FOCUS_ORDER: [Action; 7] = [
    Action::Singleplayer,
    Action::Multiplayer,
    Action::Realms,
    Action::Options,
    Action::Quit,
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
            options: Rect::new(center - 100, top + 84, 98, BUTTON_HEIGHT),
            quit: Rect::new(center + 2, top + 84, 98, BUTTON_HEIGHT),
            language: Rect::new(center - 124, top + 84, 20, 20),
            accessibility: Rect::new(center + 104, top + 84, 20, 20),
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
            // in their .mcmeta, so they use linear filtering.
            painter.rect(
                &assets.logo,
                Rect::new(center - 128, 30, 256, 44),
                [0.0, 0.0, 1024.0, 176.0],
                WHITE,
                Filter::Linear,
            );
            painter.rect(
                &assets.edition,
                Rect::new(center - 64, 67, 128, 14),
                [0.0, 0.0, 512.0, 56.0],
                WHITE,
                Filter::Linear,
            );

            self.draw_splash(&mut painter, assets, ui);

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
            widget::icon_button(
                &mut painter,
                layout.language,
                &assets.widgets,
                0,
                106,
                state_for(layout.language, mouse, focused(Action::Language)),
            );
            widget::icon_button(
                &mut painter,
                layout.accessibility,
                &assets.accessibility,
                0,
                0,
                state_for(
                    layout.accessibility,
                    mouse,
                    focused(Action::Accessibility),
                ),
            );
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
