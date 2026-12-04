//! Vanilla widgets: nine-sliced buttons, cycle buttons and sliders.
//!
//! Screens build a `Widgets` list, render it once and translate hits into
//! screen-specific actions by widget id, mirroring `ButtonWidget.onPress`.

use std::sync::Arc;

use crate::assets::{Assets, Texture};
use crate::gfx::{Filter, Painter};
use crate::gui::Rect;

const WHITE: u32 = 0xFFFF_FFFF;
const DISABLED_TEXT: u32 = 0xFFA0_A0A0;

/// Seconds since the widget layer first drew anything. Used by the vanilla
/// style scrolling label, which eases back and forth while the text is wider
/// than its widget.
fn animation_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// `AbstractWidget.renderScrollingString`: centred when it fits, otherwise it
/// slides horizontally with a sine ease at each end. The clip keeps a long
/// label inside its own button/slider instead of spilling into the neighbour.
fn draw_scrolling_label(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    text: &str,
    y: i32,
    color: u32,
) {
    let available = (rect.w - 4).max(1);
    let width = assets.font.width(text);
    painter.push_clip(rect);
    if width <= available {
        assets.font.draw_centered(
            painter,
            text,
            rect.center_x(),
            y,
            color,
            true,
        );
    } else {
        let overflow = (width - available) as f64;
        let period = (overflow * 0.5).max(3.0);
        let angle = std::f64::consts::TAU * animation_seconds() / period;
        let phase = (std::f64::consts::FRAC_PI_2 * angle.cos()).sin() * 0.5 + 0.5;
        let offset = (overflow * phase) as i32;
        assets
            .font
            .draw(painter, text, rect.x + 2 - offset, y, color, true);
    }
    painter.pop_clip();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonState {
    Normal,
    Hovered,
    Disabled,
}

/// `PressableWidget.renderWidget`: a 200x20 sprite from `widgets.png`,
/// nine-sliced with 20x4 borders, and a centred shadowed label.
pub fn button(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    label: &str,
    state: ButtonState,
) {
    let v = match state {
        ButtonState::Disabled => 46.0,
        ButtonState::Normal => 66.0,
        ButtonState::Hovered => 86.0,
    };
    painter.nine_slice(&assets.widgets, rect, 0.0, v, 200, 20, 20, 4, WHITE);
    let color = match state {
        ButtonState::Disabled => DISABLED_TEXT,
        _ => WHITE,
    };
    draw_scrolling_label(painter, assets, rect, label, rect.y + 6, color);
}

/// `SpriteIconButton`: a plain 20x20 sprite, shifted down one row when hovered.
pub fn icon_button(
    painter: &mut Painter,
    rect: Rect,
    texture: &Arc<Texture>,
    u: i32,
    v: i32,
    state: ButtonState,
) {
    let offset = match state {
        ButtonState::Hovered => 20,
        _ => 0,
    };
    painter.rect(
        texture,
        rect,
        [u as f32, (v + offset) as f32, rect.w as f32, rect.h as f32],
        WHITE,
        Filter::Nearest,
    );
}

/// `AbstractSliderButton` uses the dedicated `gui/slider.png` sprite: a dark
/// 200x20 nine-sliced groove (v=0) and an 8x20 handle (v=40, or 60 while
/// hovered/focused). Both are nine-sliced with the texture's 20x4 borders.
/// The handle is only 8 px wide, so those borders clamp to 4 px each; drawing
/// it as a plain 8x20 crop (as an earlier version did) keeps the left bevel but
/// loses the right one, which is why the knob looked like a cut-off button.
pub fn slider(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    label: &str,
    value: f32,
    state: ButtonState,
) {
    // Only the handle lights up. The groove keeps its normal sprite so a
    // focused slider does not get a white outline around the whole bar.
    let handle_v = match state {
        ButtonState::Hovered => 60.0,
        ButtonState::Normal | ButtonState::Disabled => 40.0,
    };
    painter.nine_slice(&assets.slider, rect, 0.0, 0.0, 200, 20, 20, 4, WHITE);
    let travel = (rect.w - 8).max(0);
    // Vanilla truncates `value * (width - 8)`; rounding made odd-width
    // sliders snap one pixel differently from the game.
    let x = rect.x + (value.clamp(0.0, 1.0) * travel as f32) as i32;
    painter.nine_slice(
        &assets.slider,
        Rect::new(x, rect.y, 8, rect.h),
        0.0,
        handle_v,
        200,
        20,
        20,
        4,
        WHITE,
    );
    let color = match state {
        ButtonState::Disabled => DISABLED_TEXT,
        _ => WHITE,
    };
    // The label is centred like a button's and scrolls when it does not fit,
    // matching the scrolling strings vanilla uses for widget messages.
    draw_scrolling_label(painter, assets, rect, label, rect.y + 6, color);
}

pub enum Widget {
    Button {
        rect: Rect,
        label: String,
        id: u32,
        disabled: bool,
    },
    Cycle {
        rect: Rect,
        label: String,
        value: String,
        id: u32,
    },
    Slider {
        rect: Rect,
        label: String,
        value: f32,
        id: u32,
    },
    /// A button that stays highlighted while its page is selected.
    Tab {
        rect: Rect,
        label: String,
        id: u32,
        selected: bool,
    },
}

impl Widget {
    pub fn id(&self) -> u32 {
        match self {
            Self::Button { id, .. }
            | Self::Cycle { id, .. }
            | Self::Slider { id, .. }
            | Self::Tab { id, .. } => *id,
        }
    }

    pub fn rect(&self) -> Rect {
        match self {
            Self::Button { rect, .. }
            | Self::Cycle { rect, .. }
            | Self::Slider { rect, .. }
            | Self::Tab { rect, .. } => *rect,
        }
    }

    pub fn is_slider(&self) -> bool {
        matches!(self, Self::Slider { .. })
    }

    pub fn is_disabled(&self) -> bool {
        matches!(self, Self::Button { disabled: true, .. })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Hit {
    Click(u32),
    /// Slider id and the requested value in `0..=1`.
    Slider(u32, f32),
}

pub struct Widgets {
    items: Vec<Widget>,
}

impl Default for Widgets {
    fn default() -> Self {
        Self::new()
    }
}

impl Widgets {
    pub fn new() -> Self {
        Self {
            items: Vec::with_capacity(32),
        }
    }

    pub fn button(&mut self, rect: Rect, label: impl Into<String>, id: u32) {
        self.items.push(Widget::Button {
            rect,
            label: label.into(),
            id,
            disabled: false,
        });
    }

    /// A permanently unavailable button: drawn with the disabled sprite and
    /// text, and skipped by hit testing and Tab traversal.
    pub fn disabled_button(&mut self, rect: Rect, label: impl Into<String>, id: u32) {
        self.items.push(Widget::Button {
            rect,
            label: label.into(),
            id,
            disabled: true,
        });
    }

    pub fn cycle(
        &mut self,
        rect: Rect,
        label: impl Into<String>,
        value: impl Into<String>,
        id: u32,
    ) {
        self.items.push(Widget::Cycle {
            rect,
            label: label.into(),
            value: value.into(),
            id,
        });
    }

    pub fn slider(&mut self, rect: Rect, label: impl Into<String>, value: f32, id: u32) {
        self.items.push(Widget::Slider {
            rect,
            label: label.into(),
            value,
            id,
        });
    }

    pub fn tab(&mut self, rect: Rect, label: impl Into<String>, id: u32, selected: bool) {
        self.items.push(Widget::Tab {
            rect,
            label: label.into(),
            id,
            selected,
        });
    }

    /// `focused` is the widget used most recently; its highlight stays on until
    /// the player clicks somewhere else, matching vanilla's focused widget.
    pub fn render(
        &self,
        painter: &mut Painter,
        assets: &Assets,
        mouse: (i32, i32),
        focused: Option<u32>,
    ) {
        self.render_clipped(painter, assets, mouse, focused, None);
    }

    /// `OptionsList.render`: rows are clipped to the list's rectangle, so a
    /// scrolled page never draws over the header or the footer.
    pub fn render_clipped(
        &self,
        painter: &mut Painter,
        assets: &Assets,
        mouse: (i32, i32),
        focused: Option<u32>,
        clip: Option<Rect>,
    ) {
        if let Some(clip) = clip {
            painter.push_clip(clip);
        }
        // Hovering one control while another remains the last-used one is
        // allowed; only two *focused* widgets would be wrong, and `focused`
        // is a single id.
        let hovered = self.hit(mouse).map(|hit| match hit {
            Hit::Click(id) | Hit::Slider(id, _) => id,
        });
        let focused = |id: u32| focused == Some(id);
        for widget in &self.items {
            match widget {
                Widget::Button {
                    rect,
                    label,
                    id,
                    disabled,
                } => button(
                    painter,
                    assets,
                    *rect,
                    label,
                    if *disabled {
                        ButtonState::Disabled
                    } else {
                        state_for(*rect, mouse, focused(*id))
                    },
                ),
                Widget::Cycle {
                    rect,
                    label,
                    value,
                    id,
                } => {
                    let text = format!("{label}: {value}");
                    button(
                        painter,
                        assets,
                        *rect,
                        &text,
                        state_for(*rect, mouse, focused(*id)),
                    );
                }
                Widget::Slider {
                    rect,
                    label,
                    value,
                    id,
                } => slider(
                    painter,
                    assets,
                    *rect,
                    label,
                    *value,
                    state_for(*rect, mouse, focused(*id)),
                ),
                Widget::Tab {
                    rect,
                    label,
                    id,
                    selected,
                } => {
                    // A selected tab is marked with an underline instead of the
                    // hover sprite: otherwise the selected tab and whatever the
                    // pointer hovers are outlined at the same time, which looks
                    // like two active buttons.
                    let is_hovered = hovered == Some(*id);
                    let state = if *selected && !is_hovered {
                        ButtonState::Normal
                    } else {
                        state_for(*rect, mouse, focused(*id))
                    };
                    button(painter, assets, *rect, label, state);
                    if *selected {
                        painter.fill(
                            &assets.white,
                            Rect::new(rect.x + 4, rect.y + rect.h - 2, rect.w - 8, 2),
                            WHITE,
                        );
                    }
                }
            }
        }
        if clip.is_some() {
            painter.pop_clip();
        }
    }

    /// Enabled widget ids in insertion (Tab) order.
    pub fn ids(&self) -> Vec<u32> {
        self.items
            .iter()
            .filter(|widget| !widget.is_disabled())
            .map(Widget::id)
            .collect()
    }

    /// Rectangle of a widget, used to keep tracking a slider after the
    /// pointer leaves it during a drag.
    pub fn rect_of(&self, id: u32) -> Option<Rect> {
        self.items.iter().find(|widget| widget.id() == id).map(Widget::rect)
    }

    /// Centre of a widget, used to activate it from the keyboard. Returns
    /// `None` when the id is not part of this screen.
    pub fn center(&self, id: u32) -> Option<(i32, i32)> {
        self.items
            .iter()
            .find(|widget| widget.id() == id && !widget.is_disabled())
            .map(|widget| {
                let rect = widget.rect();
                (rect.center_x(), rect.y + rect.h / 2)
            })
    }

    pub fn is_slider(&self, id: u32) -> bool {
        self.items
            .iter()
            .find(|widget| widget.id() == id)
            .is_some_and(Widget::is_slider)
    }

    pub fn hit(&self, mouse: (i32, i32)) -> Option<Hit> {
        for widget in self.items.iter().rev() {
            match widget {
                Widget::Button {
                    rect,
                    id,
                    disabled,
                    ..
                } if !disabled => {
                    if rect.contains(mouse.0, mouse.1) {
                        return Some(Hit::Click(*id));
                    }
                }
                Widget::Button { .. } => {}
                Widget::Cycle { rect, id, .. } | Widget::Tab { rect, id, .. } => {
                    if rect.contains(mouse.0, mouse.1) {
                        return Some(Hit::Click(*id));
                    }
                }
                Widget::Slider { rect, id, .. } => {
                    if rect.contains(mouse.0, mouse.1) {
                        // Vanilla centres the 8 px handle on the cursor: the
                        // hit point maps to the handle's centre, not its left
                        // edge, so clicking never snaps the knob sideways.
                        let travel = (rect.w - 8).max(1) as f32;
                        let value = ((mouse.0 - rect.x - 4) as f32 / travel).clamp(0.0, 1.0);
                        return Some(Hit::Slider(*id, value));
                    }
                }
            }
        }
        None
    }
}

pub fn state_for(rect: Rect, mouse: (i32, i32), focused: bool) -> ButtonState {
    if rect.contains(mouse.0, mouse.1) || focused {
        ButtonState::Hovered
    } else {
        ButtonState::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::{Hit, Widgets};
    use crate::gui::Rect;

    #[test]
    fn slider_maps_the_handle_centre_to_the_cursor() {
        let mut widgets = Widgets::new();
        widgets.slider(Rect::new(10, 10, 100, 20), "test", 0.0, 7);
        // The handle is 8 px wide, so the middle of the track is x = 10 + 4 + 46.
        match widgets.hit((10 + 4 + 46, 20)) {
            Some(Hit::Slider(7, value)) => assert!((value - 0.5).abs() < 0.01),
            other => panic!("expected a slider hit, got {other:?}"),
        }
        // Clicking left of the handle centre clamps to zero instead of going
        // negative, and the far right to one.
        assert!(matches!(
            widgets.hit((10, 20)),
            Some(Hit::Slider(7, value)) if value == 0.0
        ));
        assert!(matches!(
            widgets.hit((109, 20)),
            Some(Hit::Slider(7, value)) if value == 1.0
        ));
    }

    #[test]
    fn disabled_buttons_are_not_hit_or_tabbable() {
        let mut widgets = Widgets::new();
        widgets.button(Rect::new(0, 0, 100, 20), "enabled", 1);
        widgets.disabled_button(Rect::new(0, 30, 100, 20), "disabled", 2);
        assert_eq!(widgets.ids(), vec![1]);
        assert!(widgets.hit((50, 40)).is_none());
        assert!(widgets.center(2).is_none());
        assert!(widgets
            .rect_of(2)
            .is_some_and(|rect| rect.y == 30));
    }
}
