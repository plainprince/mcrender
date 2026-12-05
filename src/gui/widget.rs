//! Vanilla widgets: nine-sliced buttons, cycle buttons and sliders.
//!
//! Screens build a `Widgets` list, render it once and translate hits into
//! screen-specific actions by widget id, mirroring `ButtonWidget.onPress`.

use std::sync::Arc;

use crate::assets::{Assets, Texture};
use crate::gfx::{Filter, Painter};
use crate::gui::{Rect, Ui};

const WHITE: u32 = 0xFFFF_FFFF;
const DISABLED_TEXT: u32 = 0xFFA0_A0A0;

/// Seconds since the widget layer first drew anything. Used by the scrolling
/// label, which moves back and forth while the text is wider than its widget.
fn animation_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// `AbstractWidget.renderScrollingString`: the label runs inside a 2 px
/// padding, so a long label is clipped to that padded box. Clipping to the
/// whole widget let the text reach the sprite's border, two pixels past the
/// label's edge.
fn label_clip(rect: Rect) -> Rect {
    Rect::new(rect.x + 2, rect.y, (rect.w - 4).max(1), rect.h)
}

/// 26.3's `ActiveTextCollector.defaultScrollingHelper`: the offset is
/// `sin(pi/2 * cos(2*pi*t / e)) / 2 + 0.5` times the overflow, with
/// `e = max(overflow / 2, 3)` seconds for a full there-and-back sweep. This
/// replaced a linear sweep with a one second rest at each end, which made
/// short labels look stuck and long ones lag the game.
fn scroll_offset(overflow: f64, seconds: f64) -> f64 {
    if overflow <= 0.0 {
        return 0.0;
    }
    let period = (overflow * 0.5).max(3.0);
    let phase = (std::f64::consts::TAU * seconds / period).cos();
    let eased = (std::f64::consts::FRAC_PI_2 * phase).sin() / 2.0 + 0.5;
    overflow * eased
}

/// `AbstractWidget.renderScrollingString`: centred when it fits, otherwise it
/// scrolls at a steady speed and rests at each end. The clip keeps a long
/// label inside its own button/slider instead of spilling into the neighbour.
fn draw_scrolling_label(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    text: &str,
    y: i32,
    color: u32,
) {
    let clip = label_clip(rect);
    let available = clip.w;
    let width = assets.font.width(text);
    painter.push_clip(clip);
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
        let offset = scroll_offset(overflow, animation_seconds()) as i32;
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

/// `PressableWidget.renderWidget`: a 200x20 sprite, nine-sliced with a 3 px
/// border, and a centred shadowed label.
pub fn button(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    label: &str,
    state: ButtonState,
) {
    button_background(painter, assets, rect, state);
    let color = match state {
        ButtonState::Disabled => DISABLED_TEXT,
        _ => WHITE,
    };
    draw_scrolling_label(painter, assets, rect, label, rect.y + 6, color);
}

/// The button sprite alone, for icon buttons that draw their own label.
pub fn button_background(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    state: ButtonState,
) {
    // 26.3 keeps one file per state (`widget/button`, `_highlighted`,
    // `_disabled`) instead of 1.20.1's stacked `widgets.png` sheet. All three
    // are 200x20; the disabled art declares a 1 px border, the others 3 px.
    let (texture, border) = match state {
        ButtonState::Disabled => (&assets.buttons.disabled, 1),
        ButtonState::Normal => (&assets.buttons.normal, 3),
        ButtonState::Hovered => (&assets.buttons.highlighted, 3),
    };
    painter.nine_slice(texture, rect, 0.0, 0.0, 200, 20, border, border, WHITE);
}

/// 26.3 `SpriteIconButton`: a 20x20 button sprite with a 16x16 icon centred on
/// it. Hover only changes the button background, so the icon stays put.
pub fn sprite_icon_button(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    icon: &Arc<Texture>,
    state: ButtonState,
) {
    button_background(painter, assets, rect, state);
    // The icon is one texture pixel smaller than the 16x16 box vanilla's
    // `SpriteIconButton` declares, shrunk towards its right-centre anchor: the
    // right edge and the vertical centre stay put, the left edge moves in.
    let box_size = 16.min(rect.w).min(rect.h);
    let size = (box_size - 1).max(1);
    let icon_rect = Rect::new(
        rect.x + (rect.w - box_size) / 2 + (box_size - size),
        rect.y + (rect.h - box_size) / 2 + (box_size - size + 1) / 2,
        size,
        size,
    );
    // The sprites are not all 16x16 (26.3 ships 15x15 language/accessibility
    // art), so sample the whole texture: cropping it to 16 px zoomed the icon
    // and cut the accessibility figure off at the right edge.
    painter.rect(
        icon,
        icon_rect,
        [0.0, 0.0, icon.width as f32, icon.height as f32],
        WHITE,
        Filter::Nearest,
    );
}

/// 26.3 `MenuTabBar.MenuTabButton`: a 130x24 nine-slice tab with 2 px sides
/// and a rounded 2 px top, open at the bottom. The selected tab is the section
/// wash inside that outline, so it joins the page; the others stay dark tabs.
/// Labels are centred in the tab, three pixels lower when unselected, and the
/// selected tab draws a one-pixel focus underline inside its bottom edge.
pub fn tab(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    label: &str,
    state: ButtonState,
    selected: bool,
) {
    let texture = match (selected, state) {
        (true, ButtonState::Hovered) => &assets.tab_selected_highlighted,
        (true, _) => &assets.tab_selected,
        (false, ButtonState::Hovered) => &assets.tab_highlighted,
        (false, _) => &assets.tab,
    };
    let h = texture.height as f32;
    let left = 2.min(rect.w / 2);
    let right = left;
    let mid_w = rect.w - left - right;
    painter.rect(
        texture,
        Rect::new(rect.x, rect.y, left, rect.h),
        [0.0, 0.0, 2.0, h],
        WHITE,
        Filter::Nearest,
    );
    painter.rect(
        texture,
        Rect::new(rect.x + rect.w - right, rect.y, right, rect.h),
        [texture.width as f32 - 2.0, 0.0, 2.0, h],
        WHITE,
        Filter::Nearest,
    );
    painter.rect(
        texture,
        Rect::new(rect.x + left, rect.y, mid_w, rect.h),
        [2.0, 0.0, texture.width as f32 - 4.0, h],
        WHITE,
        Filter::Nearest,
    );
    if selected {
        // `tab_selected.png` is an outline with a transparent middle, so the
        // screen's own background shows through: 26.3 never washes the tab's
        // interior a second time. Filling it with `menu_list_background` made
        // the active tab darker than the page it belongs to.
        // `renderFocusUnderline`: one white pixel inside the bottom edge.
        let underline = (rect.w - 4).min(assets.font.width(label)).max(0);
        painter.fill(
            &assets.white,
            Rect::new(
                rect.x + (rect.w - underline) / 2,
                rect.y + rect.h - 2,
                underline,
                1,
            ),
            WHITE,
        );
    }
    // `renderLabel` centres the text in the tab, with the unselected label
    // shifted three pixels down; the font's 9 px cell is centred in that box.
    let top = if selected {
        rect.y + (rect.h - 9) / 2 + 1
    } else {
        rect.y + 3 + (rect.h - 3 - 9) / 2 + 1
    };
    assets
        .font
        .draw_centered(painter, label, rect.x + rect.w / 2, top, WHITE, true);
}

/// 26.3 `Checkbox`: a 20x20 sprite with its label 24 px to the right, centred
/// on the box. `Checkbox.SPACING` plus the sprite's own padding put the text
/// there; the label uses the normal text colour.
pub fn checkbox(
    painter: &mut Painter,
    assets: &Assets,
    rect: Rect,
    label: &str,
    state: ButtonState,
    selected: bool,
) {
    let texture = match (selected, state) {
        (true, ButtonState::Hovered) => &assets.checkbox_selected_highlighted,
        (true, _) => &assets.checkbox_selected,
        (false, ButtonState::Hovered) => &assets.checkbox_highlighted,
        (false, _) => &assets.checkbox,
    };
    painter.rect(
        texture,
        Rect::new(rect.x, rect.y, rect.w.min(CHECKBOX_BOX), rect.h.min(CHECKBOX_BOX)),
        [0.0, 0.0, texture.width as f32, texture.height as f32],
        WHITE,
        Filter::Nearest,
    );
    assets.font.draw(
        painter,
        label,
        rect.x + CHECKBOX_LABEL_GAP,
        rect.y + (rect.h - 9) / 2 + 1,
        WHITE,
        true,
    );
}

/// `Checkbox` offsets its text by 24 px from the box's left edge, and its box
/// is the 20x20 sprite.
pub const CHECKBOX_LABEL_GAP: i32 = 24;
pub const CHECKBOX_BOX: i32 = 20;

/// `AbstractSliderButton` uses the dedicated `gui/sprites/widget/slider`
/// groove: a 200x20 sprite nine-sliced with a 1 px border, plus an 8x20
/// `slider_handle` sprite of its own, which is drawn whole because its
/// nine-slice is the identity at that size. The handle has separate hovered
/// art (`slider_handle_highlighted`); the groove only changes when the slider
/// has keyboard focus, which this renderer does not track separately.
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
    painter.nine_slice(&assets.sliders.track, rect, 0.0, 0.0, 200, 20, 1, 1, WHITE);
    let travel = (rect.w - 8).max(0);
    // Vanilla truncates `value * (width - 8)`; rounding made odd-width
    // sliders snap one pixel differently from the game.
    let x = rect.x + (value.clamp(0.0, 1.0) * travel as f32) as i32;
    let handle = match state {
        ButtonState::Hovered => &assets.sliders.handle_highlighted,
        ButtonState::Normal | ButtonState::Disabled => &assets.sliders.handle,
    };
    painter.rect(
        handle,
        Rect::new(x, rect.y, 8, 20),
        [0.0, 0.0, 8.0, 20.0],
        WHITE,
        Filter::Nearest,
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
        disabled: bool,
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
    /// A 20x20 checkbox with a label to its right.
    Checkbox {
        rect: Rect,
        label: String,
        id: u32,
        checked: bool,
    },
    /// A text field. Its value is drawn by the owning screen (it needs the
    /// caret and edit state); the widget only carries the hit box and the
    /// focus-traversal id so Tab and clicks reach it like vanilla's `EditBox`.
    TextField { rect: Rect, id: u32 },
}

impl Widget {
    pub fn id(&self) -> u32 {
        match self {
            Self::Button { id, .. }
            | Self::Cycle { id, .. }
            | Self::Slider { id, .. }
            | Self::Tab { id, .. }
            | Self::Checkbox { id, .. }
            | Self::TextField { id, .. } => *id,
        }
    }

    pub fn rect(&self) -> Rect {
        match self {
            Self::Button { rect, .. }
            | Self::Cycle { rect, .. }
            | Self::Slider { rect, .. }
            | Self::Tab { rect, .. }
            | Self::Checkbox { rect, .. }
            | Self::TextField { rect, .. } => *rect,
        }
    }

    pub fn is_slider(&self) -> bool {
        matches!(self, Self::Slider { .. })
    }

    pub fn is_disabled(&self) -> bool {
        matches!(
            self,
            Self::Button { disabled: true, .. } | Self::Cycle { disabled: true, .. }
        )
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
    /// `AbstractWidget.setTooltip`: texts keyed by widget id, drawn only for
    /// the control under the pointer.
    tooltips: Vec<(u32, String)>,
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
            tooltips: Vec::new(),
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
            disabled: false,
        });
    }

    /// A cycle in 26.3's disabled state: greyed button and label, skipped by
    /// hit testing and Tab traversal.
    pub fn disabled_cycle(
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
            disabled: true,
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

    pub fn checkbox(
        &mut self,
        rect: Rect,
        label: impl Into<String>,
        id: u32,
        checked: bool,
    ) {
        self.items.push(Widget::Checkbox {
            rect,
            label: label.into(),
            id,
            checked,
        });
    }

    /// A text field's hit box. The screen paints the value and caret itself.
    pub fn text_field(&mut self, rect: Rect, id: u32) {
        self.items.push(Widget::TextField { rect, id });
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
                    disabled,
                } => {
                    let text = format!("{label}: {value}");
                    let state = if *disabled {
                        ButtonState::Disabled
                    } else {
                        state_for(*rect, mouse, focused(*id))
                    };
                    button(painter, assets, *rect, &text, state);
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
                    id: _,
                    selected,
                } => tab(
                    painter,
                    assets,
                    *rect,
                    label,
                    state_for(*rect, mouse, false),
                    *selected,
                ),
                Widget::Checkbox {
                    rect,
                    label,
                    id,
                    checked,
                } => checkbox(
                    painter,
                    assets,
                    // The stored rect is the whole control, so the label's
                    // hover highlights the box as well.
                    Rect::new(rect.x, rect.y, CHECKBOX_BOX, rect.h),
                    label,
                    state_for(*rect, mouse, focused(*id)),
                    *checked,
                ),
                Widget::TextField { .. } => {}
            }
        }
        if clip.is_some() {
            painter.pop_clip();
        }
    }

    /// Attach a tooltip to a widget id, like vanilla's
    /// `AbstractWidget.setTooltip`. [`Widgets::render_tooltip`] draws it after
    /// the widgets so a list clip or the footer can never cut it off.
    pub fn tooltip(&mut self, id: u32, text: impl Into<String>) {
        self.tooltips.push((id, text.into()));
    }

    /// Draw the tooltip of the widget under the pointer, if it has one.
    pub fn render_tooltip(
        &self,
        painter: &mut Painter,
        assets: &Assets,
        mouse: (i32, i32),
        ui: Ui,
    ) {
        let Some(hovered) = self
            .items
            .iter()
            .rev()
            .find(|widget| widget.rect().contains(mouse.0, mouse.1))
        else {
            return;
        };
        let Some(text) = self
            .tooltips
            .iter()
            .find(|(id, _)| *id == hovered.id())
            .map(|(_, text)| text.as_str())
        else {
            return;
        };
        let rect = hovered.rect();
        let placed = crate::gui::tooltip::layout(
            &assets.font,
            text,
            (ui.width, ui.height),
            mouse,
            rect,
        );
        crate::gui::tooltip::draw(painter, assets, &placed);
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
                Widget::Cycle { rect, id, disabled: false, .. } => {
                    if rect.contains(mouse.0, mouse.1) {
                        return Some(Hit::Click(*id));
                    }
                }
                Widget::Cycle { .. } => {}
                Widget::Tab { rect, id, .. } | Widget::TextField { rect, id } => {
                    if rect.contains(mouse.0, mouse.1) {
                        return Some(Hit::Click(*id));
                    }
                }
                Widget::Checkbox { rect, id, .. } => {
                    // The stored rect spans the box and its label, matching
                    // `AbstractButton`'s hit box for the whole control.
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
    use std::path::Path;

    use super::{Hit, Widgets};
    use crate::assets::Assets;
    use crate::gfx::{Command, Frame, Painter};
    use crate::gui::Rect;

    #[test]
    fn scrolling_labels_follow_vanillas_sine_ease() {
        let overflow = 120.0_f64;
        let period = (overflow * 0.5).max(3.0);
        assert_eq!(period, 60.0);
        // 26.3 starts fully right, reaches the left end at half the period and
        // comes back, with no rest at either end.
        assert!((super::scroll_offset(overflow, 0.0) - overflow).abs() < 1e-6);
        assert!(super::scroll_offset(overflow, period * 0.5).abs() < 1e-6);
        assert!((super::scroll_offset(overflow, period) - overflow).abs() < 1e-6);
        // The ease is fastest mid-sweep: a quarter period is half the overflow.
        let quarter = super::scroll_offset(overflow, period * 0.25);
        assert!((quarter - overflow * 0.5).abs() < 1e-6, "{quarter}");
        // Short overflows take the three second floor, and fitted text never
        // moves.
        assert!((super::scroll_offset(6.0, 0.0) - 6.0).abs() < 1e-6);
        assert_eq!(super::scroll_offset(0.0, 2.5), 0.0);
    }

    /// A long label must not draw over the button/slider border: vanilla
    /// clips the scrolling string to the widget's 2 px label padding.
    #[test]
    fn scrolling_labels_are_clipped_inside_the_widget_padding() {
        let assets = Assets::load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("assets");
        let mut frame = Frame::new(200, 60, 1);
        let mut painter = Painter::new(&mut frame);
        super::button(
            &mut painter,
            &assets,
            Rect::new(10, 10, 100, 20),
            "a label far wider than the button that scrolls",
            super::ButtonState::Normal,
        );
        drop(painter);
        let mut clipped = 0;
        for command in &frame.commands {
            let Command::Quads(quads) = command else {
                continue;
            };
            for quad in quads {
                let Some(clip) = quad.clip else {
                    continue;
                };
                clipped += 1;
                assert!(clip.x >= 12, "label starts at {}, past the left edge", clip.x);
                assert!(
                    clip.x + clip.w <= 108,
                    "label ends at {}, past the right edge",
                    clip.x + clip.w
                );
            }
        }
        assert!(clipped > 0, "the long label should have been clipped");
    }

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
