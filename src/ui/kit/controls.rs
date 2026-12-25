//! The panels' controls: chips, segments, switches, buttons and the search field, and the caps of
//! the keys that do the same. A control that cannot be used takes no clicks and has a neutral fill
//! with muted text, selected or not.

use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::epaint::RectShape;
use egui::{
    Align2, Color32, CursorIcon, FontId, Frame, Galley, Id, Painter, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use super::super::panel_theme::PanelTheme;
use super::super::scheme::Ink;
use super::super::widgets::{lerp, paint_seek_bar, seek_input, SeekBarOutput};
use super::super::{font_bold, font_light, with_alpha};
use super::surface::crop;
use super::{
    body_font, control_font, fill_accent, margin, paint_logo, raised, shadow, wrapping, Icon,
    ACTION_HEIGHT, CONTROL_HEIGHT, CONTROL_RADIUS, GAP_L, GAP_M, GAP_S,
};
use crate::art::{ArtTextures, NO_COVER};

/// How long a control takes to show that it is hovered, pressed or selected, in seconds.
pub const EASE: f32 = 0.12;

/// Opacity of the black that a pressed control has in dark panels, in place of its step: it goes
/// below what it lies on.
const PRESS_DEPTH: f32 = 0.16;
/// How much a press changes what the pointer lights up, in dark and in light panels. It darkens in
/// both, and so does the pointer in light ones.
const PRESS_LIGHT: [f32; 2] = [-0.6, 0.6];

/// Side of an icon, on a button and in front of a text alike.
pub const ICON: f32 = 18.0;
const MIN_CHIP: f32 = 64.0;
/// Height of an entry of a sidebar, and in a low one.
pub const NAV_HEIGHT: f32 = 40.0;
pub const NAV_LOW: f32 = 32.0;
/// Side of the icon of an entry, and from the entry's left edge to the middle of the icon: that is
/// the middle of an entry that has the icon alone.
const NAV_ICON: f32 = 20.0;
pub const NAV_MIDDLE: f32 = 20.0;
/// Side of the logo's box.
const LOGO: f32 = 26.0;
const SWITCH: Vec2 = Vec2::new(40.0, 24.0);
/// Room between the edge of a track and the segment or knob in it.
const INSET: f32 = 3.0;
/// Room between a control and the ring around it while it has the keyboard, and the ring's
/// thickness.
pub const FOCUS_GAP: f32 = 2.0;
pub const FOCUS_STROKE: f32 = 1.5;
/// Size of the text on a key cap, the cap's height, which is its least width too, the room beside
/// its text, its corner radius and the room at both sides of what joins two caps.
const CAP_TEXT: f32 = 13.0;
const CAP: f32 = 21.0;
const CAP_PAD: f32 = 5.0;
const CAP_RADIUS: f32 = 4.0;
const CAP_GAP: f32 = 4.0;
/// Opacity of a key cap's outline.
const CAP_OUTLINE: f32 = 0.45;
/// Height of a [`pill`], and opacity of 255 of the accent on one that is on, at rest and hovered.
pub const PILL_HEIGHT: f32 = 32.0;
const PILL_ON: [u8; 2] = [32, 46];
/// How far the text of such a pill goes from the accent to the colour of headings in light panels.
const PILL_DEEPER: f32 = 0.45;
/// Corner radius of a drawn key, and the most that is of its shorter side.
const KEY_RADIUS: f32 = 12.0;
const KEY_ROUND: f32 = 0.22;
/// How far the foot of a drawn key shows below its face, and the share of that a press leaves.
const KEY_FOOT: f32 = 3.0;
const KEY_PRESSED: f32 = 0.35;
/// How much brighter than a card the face of a key is in dark panels, which keeps its hue, and the
/// opacity of the white over it in light ones.
const KEY_BRIGHTER: f32 = 1.65;
const KEY_WHITE: f32 = 0.62;
/// Opacity of a key's lighter top edge and of its foot, in dark and in light panels.
const KEY_EDGE: [f32; 2] = [0.14, 0.75];
const KEY_FOOT_DEPTH: [f32; 2] = [0.34, 0.17];
/// Weight of the black in the foot of a key that is lit.
const KEY_FOOT_LIT: f32 = 0.34;
/// Opacity of the outline and of the name of a key without a use.
const KEY_OUTLINE: f32 = 0.075;
const KEY_NAME: f32 = 0.42;
/// Opacity of a key that is faded behind others.
const KEY_FADED: f32 = 0.36;
/// Sizes of a key's name, how much larger an arrow is, and of the word on a key, and the least room at both sides of the word.
const KEY_TEXT: f32 = 13.0;
const KEY_ARROW: f32 = 1.35;
const KEY_WORD: f32 = 12.0;
const KEY_WORD_PAD: f32 = 3.0;
/// From the corner of a key to its name, with a word on the key and without.
const KEY_INSET: Vec2 = Vec2::new(9.0, 6.0);
const KEY_INSET_SMALL: Vec2 = Vec2::new(6.0, 3.0);
/// Side of a key's icon relative to the key's height, with a word and without, and the least and
/// the most of it in points.
const KEY_ICON: [f32; 2] = [0.32, 0.4];
const KEY_ICON_SIDES: [f32; 2] = [16.0, 28.0];
/// How many times as wide as high a key is that has its icon in the middle without a word too.
const KEY_WIDE: f32 = 4.0;
/// From the bottom edge of a key to the middle of its word.
const KEY_WORD_RISE: f32 = 14.0;
/// Side of the icon that is beside the name of a low key.
const KEY_SIDE_ICON: f32 = 17.0;
/// Side of the icon on a play button, relative to the button's, and the size of the button while
/// it is pressed.
const PLAY_ICON: f32 = 0.42;
const PLAY_PRESSED: f32 = 0.92;
/// Thickness of a seek bar, which thickens under the pointer, and the room around it that takes
/// clicks.
const SEEK_TRACK: f32 = 4.0;
const SEEK_REACH: Vec2 = Vec2::new(6.0, 16.0);
/// Size of the icon of a [`BarButton`] under the pointer and while it is pressed, and the radius of
/// the dot below one that is on and how far below the middle that is.
const BAR_BUTTON_LIT: f32 = 1.12;
const BAR_BUTTON_PRESSED: f32 = 0.9;
const ON_DOT: f32 = 2.0;
const ON_DOT_DROP: f32 = 18.0;
/// Corner radius of a tile.
const TILE_RADIUS: f32 = 16.0;
/// Thickness of the line along the foot of a tile, at rest and under the pointer, and opacity of 255
/// of the part ahead.
const TILE_LINE: [f32; 2] = [3.0, 7.0];
const TRACK: u8 = 34;
/// Radius of the handle of such a line and of a [`level_slider`], the room between the slider's
/// ends and its handle, and the slider's thickness.
const HANDLE: f32 = 7.0;
const LEVEL_TRACK: f32 = 4.0;
/// Corner radius of a small cover.
const COVER_RADIUS: f32 = 8.0;

fn sense(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// Shows the pointing hand over what takes clicks.
fn point(response: Response, enabled: bool) -> Response {
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Clickable rect of `size` with a pointing-hand cursor, or hover-only when not `enabled`.
pub fn hit(ui: &mut Ui, size: Vec2, enabled: bool) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(size, sense(enabled));
    (rect, point(response, enabled))
}

/// As [`hit`], on a `rect` that is laid out already.
pub fn hit_at(ui: &Ui, rect: Rect, id: Id, enabled: bool) -> Response {
    point(ui.interact(rect, id, sense(enabled)), enabled)
}

/// How far a control has eased into being hovered and into being pressed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Touch {
    hover: f32,
    press: f32,
}

impl Touch {
    /// The translucent fill of a control. In dark panels a press takes it further down than the
    /// pointer takes it up.
    fn fill(self, t: &PanelTheme) -> Color32 {
        let sunk = self.press * (1.0 - t.light);
        let light = lerp(self.hover, self.light(t), t.light);
        let pressed = with_alpha(Color32::BLACK, PRESS_DEPTH);
        t.lit_step(light).lerp_to_gamma(pressed, sunk)
    }

    /// How far the accent is lit up: less than 0 when it is pressed.
    pub(super) fn accent(self) -> f32 {
        self.hover - 2.0 * self.press
    }

    /// How far the control is lit up, more than 1 when it is pressed in a light panel.
    pub(super) fn light(self, t: &PanelTheme) -> f32 {
        let [dark, light] = PRESS_LIGHT;
        self.hover * (1.0 + self.press * lerp(dark, light, t.light))
    }
}

pub(super) fn touch(ui: &Ui, response: &Response, enabled: bool) -> Touch {
    let ease = |what: &str, on| {
        let id = response.id.with(what);
        ui.ctx().animate_bool_with_time(id, on, EASE)
    };
    let hovered = enabled && response.hovered();
    Touch {
        hover: ease("hover", hovered),
        press: ease("press", hovered && response.is_pointer_button_down_on()),
    }
}

/// An opacity of 255 between `rest` and `hot`.
fn glow(rest: u8, hot: u8, light: f32) -> u8 {
    lerp(f32::from(rest), f32::from(hot), light).round() as u8
}

/// Rings a control of `radius` over `rect` while it has the keyboard.
fn ring_focus(ui: &Ui, t: &PanelTheme, response: &Response, rect: Rect, radius: f32) {
    if response.has_focus() {
        let gap = t.px(FOCUS_GAP);
        let stroke = Stroke::new(t.px(FOCUS_STROKE), t.accent);
        ui.painter()
            .rect_stroke(rect.expand(gap), radius + gap, stroke, StrokeKind::Outside);
    }
}

/// The square for an icon in the middle of `rect`.
fn icon_place(t: &PanelTheme, rect: Rect) -> Rect {
    Rect::from_center_size(rect.center(), Vec2::splat(t.px(ICON)))
}

/// Width of a [`chip`] reading `text`, on the grid that egui lays out on, so that the
/// chip takes just this much room.
pub fn chip_width(ui: &Ui, t: &PanelTheme, text: &str) -> f32 {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), control_font(t), Color32::PLACEHOLDER);
    (galley.size().x + 2.0 * t.px(GAP_M))
        .max(t.px(MIN_CHIP))
        .round_ui()
}

/// A small button for a choice, filled with the accent when `on`, or for a side action.
pub fn chip(ui: &mut Ui, t: &PanelTheme, text: &str, on: bool, enabled: bool) -> Response {
    let size = Vec2::new(chip_width(ui, t, text), t.px(CONTROL_HEIGHT));
    let (rect, response) = hit(ui, size, enabled);
    let touch = touch(ui, &response, enabled);
    let on_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("on"), on, EASE);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = if enabled {
        let on = t.lit_accent(touch.accent());
        painter.rect_filled(rect, radius, touch.fill(t).lerp_to_gamma(on, on_t));
        t.text.lerp_to_gamma(t.on_accent, on_t)
    } else {
        painter.rect_filled(rect, radius, t.disabled_fill(on));
        t.disabled_text()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        control_font(t),
        color,
    );
    ring_focus(ui, t, &response, rect, radius);
    response
}

/// Width of each segment of a [`segmented`] control, without the room at its ends.
fn segment_widths(ui: &Ui, t: &PanelTheme, options: &[&str]) -> Vec<f32> {
    let width = |text: &&str| {
        let galley =
            ui.painter()
                .layout_no_wrap((*text).to_owned(), control_font(t), Color32::PLACEHOLDER);
        (galley.size().x + 2.0 * t.px(GAP_M)).round_ui()
    };
    options.iter().map(width).collect()
}

/// The least width of a [`segmented`] control, which has all options on one line.
pub fn segmented_width(ui: &Ui, t: &PanelTheme, options: &[&str]) -> f32 {
    segment_widths(ui, t, options).iter().sum::<f32>() + 2.0 * t.px(INSET)
}

/// Options that exclude each other, side by side in one track, with `selected` filled; it takes
/// the whole width of a justified layout. Without room for all on one line they are chips that
/// wrap. Returns the response of each option.
pub fn segmented(
    ui: &mut Ui,
    t: &PanelTheme,
    options: &[&str],
    selected: usize,
    enabled: bool,
) -> Vec<Response> {
    let room = ui.available_width();
    let least = segmented_width(ui, t, options);
    if least > room {
        return wrapping(ui, t, |ui| {
            let chips = options.iter().enumerate();
            chips
                .map(|(i, text)| chip(ui, t, text, i == selected, enabled))
                .collect()
        });
    }
    let width = if ui.layout().horizontal_justify() {
        room
    } else {
        least
    };
    let size = Vec2::new(width, t.px(CONTROL_HEIGHT));
    let (track, track_response) = ui.allocate_exact_size(size, Sense::hover());
    let id = track_response.id;
    let inset = t.px(INSET);
    let radius = t.px(CONTROL_RADIUS);
    let depth = if enabled { 1.0 } else { 0.5 };
    let fill = t.step.gamma_multiply(depth);
    ui.painter().rect_filled(track, radius, fill);

    // Room to spare goes to all alike.
    let extra = (width - least) / options.len().max(1) as f32;
    let mut left = track.left() + inset;
    let segments: Vec<Rect> = segment_widths(ui, t, options)
        .into_iter()
        .map(|w| {
            let from = left;
            left += w + extra;
            Rect::from_x_y_ranges(from.round_ui()..=left.round_ui(), track.y_range())
                .shrink2(Vec2::new(0.0, inset))
        })
        .collect();
    let responses: Vec<Response> = segments
        .iter()
        .enumerate()
        // Clicks reach a segment from the edge of the track on.
        .map(|(i, segment)| {
            let mut place = segment.expand2(Vec2::new(0.0, inset));
            if i == 0 {
                place.min.x = track.left();
            }
            if i + 1 == segments.len() {
                place.max.x = track.right();
            }
            hit_at(ui, place, id.with(i), enabled)
        })
        .collect();
    let touches: Vec<Touch> = responses.iter().map(|r| touch(ui, r, enabled)).collect();

    // The filled segment slides from one option to the next.
    let at = ui
        .ctx()
        .animate_value_with_time(id.with("at"), selected as f32, EASE);
    let radius = radius - inset;
    let painter = ui.painter();
    for (i, (segment, touch)) in segments.iter().zip(&touches).enumerate() {
        if i != selected {
            let lit = t.layer(glow(0, 16, touch.light(t)));
            painter.rect_filled(*segment, radius, lit);
        }
    }
    let before = segments.get(at.floor() as usize);
    let after = segments.get(at.ceil() as usize);
    if let Some((before, after)) = before.zip(after) {
        let place = before.lerp_towards(after, at.fract());
        let fill = if enabled {
            t.lit_accent(touches.get(selected).map_or(0.0, |touch| touch.accent()))
        } else {
            t.disabled_fill(true)
        };
        painter.rect_filled(place, radius, fill);
    }
    for (i, (text, segment)) in options.iter().zip(&segments).enumerate() {
        let color = if enabled {
            let covered = (1.0 - (at - i as f32).abs()).max(0.0);
            let rest = t
                .body
                .lerp_to_gamma(t.heading, touches[i].light(t).min(1.0));
            rest.lerp_to_gamma(t.on_accent, covered)
        } else {
            t.disabled_text()
        };
        painter.text(
            segment.center(),
            Align2::CENTER_CENTER,
            text,
            control_font(t),
            color,
        );
        ring_focus(ui, t, &responses[i], *segment, radius);
    }
    responses
}

pub(super) fn switch_size(t: &PanelTheme) -> Vec2 {
    Vec2::new(t.px(SWITCH.x), t.px(SWITCH.y))
}

/// Paints a switch over `rect`, which `response` is for, as far along as it has eased, and lit up by
/// `touch`.
pub(super) fn paint_switch(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    response: &Response,
    on: bool,
    enabled: bool,
    touch: Touch,
) {
    let on_t = ui.ctx().animate_bool_with_time(response.id, on, EASE);
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    let knob = if enabled {
        painter.rect_filled(rect, radius, t.switch_track(touch.light(t)));
        if on_t > 0.0 {
            let mut painter = painter.clone();
            painter.multiply_opacity(on_t);
            fill_accent(&painter, t, rect, radius, touch.accent());
        }
        t.switch_knob().lerp_to_gamma(t.on_accent, on_t)
    } else {
        let track = t.disabled_fill(on);
        painter.rect_filled(rect, radius, track);
        t.disabled_text().lerp_to_gamma(t.card.blend(track), 0.4)
    };
    let x = rect.left() + radius + on_t * (rect.width() - rect.height());
    let center = Pos2::new(x, rect.center().y);
    painter.circle_filled(center, radius - t.px(INSET), knob);
    ring_focus(ui, t, response, rect, radius);
}

/// How much a [`button`] stands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    /// The panel's main action, filled with the accent.
    Primary,
    Secondary,
    /// No fill until it is hovered.
    Quiet,
}

/// One of a panel's main buttons, with `icon` in front of its text.
pub fn button(
    ui: &mut Ui,
    t: &PanelTheme,
    emphasis: Emphasis,
    icon: Option<Icon>,
    text: &str,
    enabled: bool,
) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), control_font(t), Color32::PLACEHOLDER);
    let pad = t.px(GAP_L);
    let lead = icon.map_or(0.0, |_| t.px(ICON) + t.px(GAP_S));
    let size = Vec2::new(2.0 * pad + lead + galley.size().x, t.px(ACTION_HEIGHT));
    let (rect, response) = hit(ui, size, enabled);
    let touch = touch(ui, &response, enabled);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = match (emphasis, enabled) {
        (Emphasis::Quiet, true) => {
            painter.rect_filled(rect, radius, t.layer(glow(0, 14, touch.light(t))));
            t.heading
        }
        (Emphasis::Quiet, false) => t.disabled_text(),
        (_, false) => {
            let fill = t.disabled_fill(emphasis == Emphasis::Primary);
            painter.rect_filled(rect, radius, fill);
            t.disabled_text()
        }
        (Emphasis::Primary, true) => {
            fill_accent(painter, t, rect, radius, touch.accent());
            t.on_accent
        }
        (Emphasis::Secondary, true) => {
            painter.rect_filled(rect, radius, touch.fill(t));
            t.heading
        }
    };
    let left = rect.left_center() + Vec2::new(pad, 0.0);
    if let Some(icon) = icon {
        let side = Vec2::splat(t.px(ICON));
        icon.paint(painter, Align2::LEFT_CENTER.anchor_size(left, side), color);
    }
    let text = Align2::LEFT_CENTER.anchor_size(left + Vec2::new(lead, 0.0), galley.size());
    painter.galley(text.min, galley, color);
    ring_focus(ui, t, &response, rect, radius);
    response
}

/// An entry of a window's sidebar.
#[derive(Clone, Copy, Debug)]
pub struct NavItem<'a> {
    pub icon: Icon,
    pub label: &'a str,
    /// It is the page that is showing.
    pub on: bool,
    /// Why the entry cannot be used, or `None` when it can.
    pub blocked: Option<&'a str>,
    /// Opacity of the label. At 0, with the icon alone, it is a tooltip instead.
    pub names: f32,
    /// [`NAV_HEIGHT`] or [`NAV_LOW`], scaled.
    pub height: f32,
}

/// Draws `item` as a row as wide as the sidebar has room for, which is filled only while it is on or
/// under the pointer.
pub fn nav_item(ui: &mut Ui, t: &PanelTheme, item: &NavItem<'_>) -> Response {
    let enabled = item.blocked.is_none();
    let size = Vec2::new(ui.available_width(), item.height);
    let (rect, response) = hit(ui, size, enabled);
    let touch = touch(ui, &response, enabled);
    let on_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("on"), item.on, EASE);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = if enabled {
        painter.rect_filled(rect, radius, t.layer(glow(0, 14, touch.light(t))));
        if on_t > 0.0 {
            let mut painter = painter.clone();
            painter.multiply_opacity(on_t);
            fill_accent(&painter, t, rect, radius, touch.accent());
        }
        let rest = t.text.lerp_to_gamma(t.heading, touch.hover);
        rest.lerp_to_gamma(t.on_accent, on_t)
    } else {
        t.disabled_text()
    };
    let middle = rect.left_center() + Vec2::new(t.px(NAV_MIDDLE), 0.0);
    let icon = Rect::from_center_size(middle, Vec2::splat(t.px(NAV_ICON)));
    item.icon.paint(painter, icon, color);
    if item.names > 0.0 {
        let at = icon.right_center() + Vec2::new(t.px(GAP_M), 0.0);
        let color = color.gamma_multiply(item.names);
        let font = if item.on {
            control_font(t)
        } else {
            body_font(t)
        };
        painter.text(at, Align2::LEFT_CENTER, item.label, font, color);
    }
    ring_focus(ui, t, &response, rect, radius);
    match (item.names <= 0.0, item.blocked) {
        (false, None) => response,
        (false, Some(why)) => response.on_hover_text(why),
        (true, None) => response.on_hover_text(item.label),
        (true, Some(why)) => response.on_hover_text(format!("{}\n{why}", item.label)),
    }
}

/// The logo in the middle of `rect`, in one colour and without a fill in any state. A click on it does
/// what `does` says; without that it is a mark alone.
pub fn logo_button(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, does: Option<&str>) -> Response {
    let response = hit_at(ui, rect, id, does.is_some());
    let touch = touch(ui, &response, does.is_some());
    let color = t.text.lerp_to_gamma(t.heading, touch.hover);
    let place = Rect::from_center_size(rect.center(), Vec2::splat(t.px(LOGO)));
    paint_logo(ui.painter(), place, color);
    ring_focus(ui, t, &response, rect, t.px(CONTROL_RADIUS));
    match does {
        Some(does) => response.on_hover_text(does),
        None => response,
    }
}

/// A round button with only an icon, laid over `rect`; `on` while what it opens is showing or what
/// it turns on is on.
pub fn icon_button(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    id: Id,
    icon: Icon,
    on: bool,
    enabled: bool,
) -> Response {
    let response = hit_at(ui, rect, id, enabled);
    let touch = touch(ui, &response, enabled);
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), on, EASE);
    let rest = t.layer(glow(0, 22, touch.light(t)));
    let fill = rest.lerp_to_gamma(t.wash(glow(44, 60, touch.light(t))), on_t);
    let color = if enabled {
        let rest = t.text.lerp_to_gamma(t.heading, touch.hover);
        rest.lerp_to_gamma(t.accent, on_t)
    } else {
        t.disabled_text()
    };
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    painter.circle_filled(rect.center(), radius, fill);
    icon.paint(painter, icon_place(t, rect), color);
    ring_focus(ui, t, &response, rect, radius);
    response
}

/// A button of a floating bar: a plain icon.
#[derive(Clone, Copy, Debug)]
pub struct BarButton {
    pub icon: Icon,
    /// Side of the icon's box.
    pub side: f32,
    /// What it turns on is on: it has the accent and a dot below it.
    pub on: bool,
    pub enabled: bool,
}

/// Draws `button` in the middle of `rect`, all of which takes clicks.
pub fn bar_button(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, button: &BarButton) -> Response {
    let BarButton { icon, on, .. } = *button;
    let response = hit_at(ui, rect, id, button.enabled);
    let touch = touch(ui, &response, button.enabled);
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), on, EASE);
    let color = if button.enabled {
        let rest = t.text.lerp_to_gamma(t.heading, touch.hover);
        rest.lerp_to_gamma(t.accent, on_t)
    } else {
        t.disabled_text()
    };
    let painter = ui.painter();
    let hovered = lerp(1.0, BAR_BUTTON_LIT, touch.hover);
    let side = t.px(button.side) * lerp(hovered, BAR_BUTTON_PRESSED, touch.press);
    let place = Rect::from_center_size(rect.center(), Vec2::splat(side));
    icon.paint(painter, place, color);
    if on_t > 0.0 {
        let dot = rect.center() + Vec2::new(0.0, t.px(ON_DOT_DROP));
        let color = color.gamma_multiply(on_t);
        painter.circle_filled(dot, t.px(ON_DOT), color);
    }
    ring_focus(ui, t, &response, rect, rect.height() / 2.0);
    response
}

/// Paints a tile over `rect`, on a floating bar: a faint step lighter than that.
pub fn paint_tile(painter: &Painter, t: &PanelTheme, rect: Rect) {
    painter.rect_filled(rect, t.px(TILE_RADIUS), t.step);
}

/// Paints how far something is, from 0 to 1, as a line along the foot of the tile over `rect`, cut
/// off by its corners. Lit up by `hover`, up to 1, it is thicker and has a handle.
pub fn paint_tile_line(painter: &Painter, t: &PanelTheme, rect: Rect, progress: f32, hover: f32) {
    let [rest, hovered] = TILE_LINE;
    let line = rect.with_min_y(rect.bottom() - lerp(t.px(rest), t.px(hovered), hover));
    let end = line.left() + line.width() * progress.clamp(0.0, 1.0);
    // The whole tile, of which only the line shows, so that the corners fit.
    let part = |part: Rect, color| {
        let clip = part.intersect(painter.clip_rect());
        let painter = painter.with_clip_rect(clip);
        painter.rect_filled(rect, t.px(TILE_RADIUS), color);
    };
    part(line.with_min_x(end), t.layer(TRACK));
    part(line.with_max_x(end), t.accent);
    if hover > 0.0 {
        // It stays on the line where the corners cut that off.
        let radius = t.px(HANDLE);
        let x = end.clamp(
            line.left() + radius,
            (line.right() - radius).max(line.left() + radius),
        );
        painter.circle_filled(Pos2::new(x, line.center().y), radius * hover, t.accent);
    }
}

/// An upright slider over `rect` that shows `level`, from 0 at the bottom to 1. Returns the level
/// that the pointer sets while it holds the slider and as it lets go.
pub fn level_slider(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, level: f32) -> Option<f32> {
    let response = point(ui.interact(rect, id, Sense::DRAG | Sense::CLICK), true);
    let touch = touch(ui, &response, true);
    let size = Vec2::new(t.px(LEVEL_TRACK), rect.height() - 2.0 * t.px(HANDLE));
    let track = Rect::from_center_size(rect.center(), size);
    let held = response.is_pointer_button_down_on()
        || response.dragged()
        || response.drag_stopped()
        || response.clicked();
    let pointer = response.interact_pointer_pos().filter(|_| held);
    let set = pointer.map(|at| ((track.bottom() - at.y) / track.height()).clamp(0.0, 1.0));
    let level = set.unwrap_or(level).clamp(0.0, 1.0);

    let painter = ui.painter();
    let radius = track.width() / 2.0;
    let y = lerp(track.bottom(), track.top(), level);
    painter.rect_filled(track, radius, t.layer(TRACK));
    painter.rect_filled(track.with_min_y(y), radius, t.accent);
    let handle = t.px(HANDLE) * lerp(1.0, BAR_BUTTON_LIT, touch.hover);
    painter.circle_filled(Pos2::new(track.center().x, y), handle, t.accent);
    set
}

/// The round button that plays or, while `playing`, pauses, laid over `rect` and filled with the
/// accent.
pub fn play_button(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    id: Id,
    playing: bool,
    enabled: bool,
) -> Response {
    let response = hit_at(ui, rect, id, enabled);
    let touch = touch(ui, &response, enabled);
    let side = rect.height() * lerp(1.0, PLAY_PRESSED, touch.press);
    let disc = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let painter = ui.painter();
    let color = if enabled {
        fill_accent(painter, t, disc, side / 2.0, touch.accent());
        t.on_accent
    } else {
        painter.circle_filled(disc.center(), side / 2.0, t.disabled_fill(true));
        t.disabled_text()
    };
    let icon = if playing { Icon::Pause } else { Icon::Play };
    let place = Rect::from_center_size(disc.center(), Vec2::splat(side * PLAY_ICON));
    icon.paint(painter, place, color);
    ring_focus(ui, t, &response, rect, rect.height() / 2.0);
    response
}

/// A seek bar along the middle of `rect`, filled up to `progress`, or to the pointer that drags it.
pub fn seek_bar(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    id: Id,
    progress: f32,
    enabled: bool,
) -> SeekBarOutput {
    let size = Vec2::new(rect.width(), t.px(SEEK_TRACK));
    let track = Rect::from_center_size(rect.center(), size);
    let mut bar = seek_input(ui, id, track, SEEK_REACH * t.scale, progress, enabled);
    // It stays where it is let go: the progress follows only once the seek is sent.
    bar.shown = bar.seek.unwrap_or(bar.shown);
    let ink = Ink {
        text: if enabled { t.accent } else { t.disabled_text() },
        soft: t.body,
        track: t.layer(30),
    };
    paint_seek_bar(ui.painter(), track, bar.shown, bar.hover, &ink);
    bar
}

/// Paints a small copy of a song's `cover` over the square `rect`, or a note on a quiet square for
/// a song without one.
pub fn paint_cover(painter: &Painter, t: &PanelTheme, rect: Rect, cover: Option<&ArtTextures>) {
    let radius = t.px(COVER_RADIUS);
    // The small copy of a missing cover is larger than the pixel that stands for it.
    let Some(cover) = cover.filter(|art| art.cover.size() != NO_COVER) else {
        painter.rect_filled(rect, radius, t.layer(14));
        Icon::Song.paint(painter, icon_place(t, rect), t.muted);
        return;
    };
    let uv = crop(cover.small.size_vec2(), rect.size());
    let shape = RectShape::filled(rect, radius, Color32::WHITE);
    painter.add(shape.with_texture(cover.small.id(), uv));
}

/// A square button that floats over the display, laid over `rect`. It never has the keyboard.
pub fn floating_button(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, icon: Icon) -> Response {
    let response = point(ui.interact(rect, id, Sense::CLICK), true);
    let touch = touch(ui, &response, true);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    painter.add(shadow(t, 2.0, 12.0, 110).as_shape(rect, radius));
    let fill = t.lit(t.card, touch.light(t));
    painter.extend(raised(t, rect, radius, fill));
    let color = t.text.lerp_to_gamma(t.heading, touch.hover);
    icon.paint(painter, icon_place(t, rect), color);
    response
}

/// A small square button that changes a value by a step or sets it, laid over `rect`.
pub fn nudge(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, icon: Icon, enabled: bool) -> Response {
    let response = hit_at(ui, rect, id, enabled);
    let touch = touch(ui, &response, enabled);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = if enabled {
        painter.rect_filled(rect, radius, touch.fill(t));
        t.heading
    } else {
        painter.rect_filled(rect, radius, t.disabled_fill(false));
        t.disabled_text()
    };
    icon.paint(painter, icon_place(t, rect), color);
    ring_focus(ui, t, &response, rect, radius);
    response
}

fn is_arrow(text: &str) -> bool {
    text.chars().all(|c| ('\u{2190}'..='\u{21ff}').contains(&c))
}

/// Monospace, or for arrows the proportional font, whose arrows are larger.
fn cap_font(t: &PanelTheme, text: &str) -> FontId {
    if is_arrow(text) {
        font_light(t.px(CAP_TEXT))
    } else {
        FontId::monospace(t.px(CAP_TEXT))
    }
}

/// The text of a small key cap and the width of the cap.
fn cap_text(painter: &Painter, t: &PanelTheme, text: &str) -> (Arc<Galley>, f32) {
    let galley = painter.layout_no_wrap(text.to_owned(), cap_font(t, text), t.text);
    let width = (galley.size().x + 2.0 * t.px(CAP_PAD)).max(t.px(CAP));
    (galley, width)
}

/// Paints the outlined cap of the key named `text`, its left edge on `left_center`; returns its
/// width.
pub fn paint_key_cap(painter: &Painter, t: &PanelTheme, text: &str, left_center: Pos2) -> f32 {
    let (galley, width) = cap_text(painter, t, text);
    let size = Vec2::new(width, t.px(CAP));
    let cap = Align2::LEFT_CENTER.anchor_size(left_center, size);
    let radius = t.px(CAP_RADIUS);
    // A whole outline would stand out more than what the key does.
    let stroke = Stroke::new(t.px(1.0), with_alpha(t.outline, CAP_OUTLINE));
    painter.rect(cap, radius, t.step, stroke, StrokeKind::Inside);
    let place = Align2::CENTER_CENTER.anchor_size(cap.center(), galley.size());
    painter.galley(place.min, galley, t.text);
    width
}

/// Paints the quiet `text` between two key caps, such as `+` or `/`, where the first cap ends;
/// returns how far the second is from it.
pub fn paint_key_join(painter: &Painter, t: &PanelTheme, text: &str, left_center: Pos2) -> f32 {
    let at = left_center + Vec2::new(t.px(CAP_GAP), 0.0);
    let font = cap_font(t, text);
    let place = painter.text(at, Align2::LEFT_CENTER, text, font, t.muted);
    place.width() + 2.0 * t.px(CAP_GAP)
}

/// How wide [`paint_key_cap`] paints `text`.
pub fn key_cap_width(painter: &Painter, t: &PanelTheme, text: &str) -> f32 {
    cap_text(painter, t, text).1
}

/// How wide [`paint_key_join`] paints `text`.
pub fn key_join_width(painter: &Painter, t: &PanelTheme, text: &str) -> f32 {
    let font = cap_font(t, text);
    let galley = painter.layout_no_wrap(text.to_owned(), font, t.muted);
    galley.size().x + 2.0 * t.px(CAP_GAP)
}

/// How the contents of a drawn key are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyForm {
    /// The name in the corner, the icon in the middle and the word below it.
    Word,
    /// The name in one corner and the icon in the one across from it.
    Icon,
    /// The name with the icon beside it, for a low key. A narrow one has the name alone.
    Low,
}

/// A key of a drawn keyboard.
#[derive(Clone, Copy, Debug)]
pub struct DrawnKey<'a> {
    pub name: &'a str,
    /// What the key does, as an icon and a word. A key without a use is a faint outline.
    pub does: Option<(Icon, &'a str)>,
    pub form: KeyForm,
}

/// How far a drawn key is lit up in the accent, faded behind others and pressed down.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyLook {
    pub lit: f32,
    pub faded: f32,
    pub pressed: f32,
}

fn key_word_font(t: &PanelTheme) -> FontId {
    font_light(t.px(KEY_WORD))
}

/// The least width of a drawn key with `word` on it.
pub fn key_word_width(painter: &Painter, t: &PanelTheme, word: &str) -> f32 {
    let galley = painter.layout_no_wrap(word.to_owned(), key_word_font(t), Color32::PLACEHOLDER);
    galley.size().x + 2.0 * t.px(KEY_WORD_PAD)
}

/// Paints `key` over `rect`: one with a use as a raised cap, the others as an outline.
pub fn paint_key(painter: &Painter, t: &PanelTheme, rect: Rect, key: &DrawnKey<'_>, look: KeyLook) {
    let radius = t.px(KEY_RADIUS).min(KEY_ROUND * rect.size().min_elem());
    let Some((icon, word)) = key.does else {
        let stroke = Stroke::new(t.px(1.0), with_alpha(t.heading, KEY_OUTLINE));
        painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
        let color = with_alpha(t.muted, KEY_NAME);
        let font = key_word_font(t);
        painter.text(rect.center(), Align2::CENTER_CENTER, key.name, font, color);
        return;
    };
    let mut painter = painter.clone();
    painter.multiply_opacity(lerp(1.0, KEY_FADED, look.faded));
    let of = |[dark, light]: [f32; 2]| lerp(dark, light, t.light);

    // The face covers all of the foot but its lower edge, and goes down with a press.
    let foot = t.px(KEY_FOOT);
    let down = foot * (1.0 - KEY_PRESSED) * look.pressed;
    let face = Rect::from_min_max(
        rect.min + Vec2::new(0.0, down),
        rect.max - Vec2::new(0.0, foot - down),
    );
    let rest = with_alpha(Color32::BLACK, of(KEY_FOOT_DEPTH));
    let deep = t.accent.blend(with_alpha(Color32::BLACK, KEY_FOOT_LIT));
    let below = rect.with_min_y(face.top());
    painter.rect_filled(below, radius, rest.lerp_to_gamma(deep, look.lit));
    // Solid under a translucent face, so that the foot does not show through it.
    let brighter = |part: u8| (f32::from(part) * KEY_BRIGHTER).min(255.0) as u8;
    let [red, green, blue, _] = t.card.to_array().map(brighter);
    let white = t.card.blend(with_alpha(Color32::WHITE, KEY_WHITE));
    let solid = Color32::from_rgb(red, green, blue).lerp_to_gamma(white, t.light);
    let accent = t.lit_accent(-look.pressed);
    let edge = solid.blend(with_alpha(Color32::WHITE, of(KEY_EDGE)));
    painter.rect_filled(face, radius, edge.lerp_to_gamma(accent, look.lit));
    let inner = face.with_min_y(face.top() + t.px(1.0));
    painter.rect_filled(inner, radius, solid.lerp_to_gamma(accent, look.lit));

    let ink = t.text.lerp_to_gamma(t.on_accent, look.lit);
    let strong = t.heading.lerp_to_gamma(t.on_accent, look.lit);
    // Arrows are small for their size.
    let larger = if is_arrow(key.name) { KEY_ARROW } else { 1.0 };
    let font = font_bold(t.px(larger * KEY_TEXT));
    let name = painter.layout_no_wrap(key.name.to_owned(), font, strong);
    let [least, most] = KEY_ICON_SIDES.map(|side| t.px(side));
    let share = KEY_ICON[usize::from(key.form != KeyForm::Word)];
    // By the height, so that wide keys have it as large as the others.
    let side = Vec2::splat((share * rect.height()).clamp(least, most).round_ui());
    if key.form == KeyForm::Low {
        let side = Vec2::splat(t.px(KEY_SIDE_ICON));
        let gap = t.px(GAP_S) * 0.75;
        let both = name.size().x + gap + side.x;
        let beside = both + 2.0 * t.px(KEY_WORD_PAD) <= face.width();
        let width = if beside { both } else { name.size().x };
        let left = face.center() - Vec2::new(width / 2.0, 0.0);
        if beside {
            let at = left + Vec2::new(name.size().x + gap, 0.0);
            icon.paint(&painter, Align2::LEFT_CENTER.anchor_size(at, side), ink);
        }
        let place = Align2::LEFT_CENTER.anchor_size(left, name.size());
        painter.galley(place.min, name, strong);
        return;
    }
    let words = key.form == KeyForm::Word;
    let inset = if words { KEY_INSET } else { KEY_INSET_SMALL };
    let inset = Vec2::new(t.px(inset.x), t.px(inset.y));
    painter.galley(face.min + inset, name, strong);
    let at = if words {
        let at = face.center_bottom() - Vec2::new(0.0, t.px(KEY_WORD_RISE));
        painter.text(at, Align2::CENTER_CENTER, word, key_word_font(t), ink);
        // Between the name and the word.
        Pos2::new(at.x, lerp(face.top(), at.y, 0.6))
    } else if face.width() > KEY_WIDE * face.height() {
        face.center()
    } else {
        // In the corner across from the name.
        face.max - Vec2::splat(t.px(KEY_INSET_SMALL.x)) - side / 2.0
    };
    icon.paint(&painter, Rect::from_center_size(at, side), ink);
}

/// Width of a [`pill`] reading `text`.
pub fn pill_width(painter: &Painter, t: &PanelTheme, text: &str) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), control_font(t), Color32::PLACEHOLDER);
    (galley.size().x + 2.0 * t.px(GAP_L)).round_ui()
}

/// A choice with round ends over `rect`, softly tinted with the accent while it is `on`.
pub fn pill(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, text: &str, on: bool) -> Response {
    let response = hit_at(ui, rect, id, true);
    let touch = touch(ui, &response, true);
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), on, EASE);
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    let [rest, hot] = PILL_ON;
    let tint = t.wash(glow(rest, hot, touch.light(t).clamp(0.0, 1.0)));
    painter.rect_filled(rect, radius, touch.fill(t).lerp_to_gamma(tint, on_t));
    let font = if on { control_font(t) } else { body_font(t) };
    let color = t.text.lerp_to_gamma(t.heading, touch.hover);
    // On its own tint a dark accent has to be darker still.
    let chosen = t.accent.lerp_to_gamma(t.heading, PILL_DEEPER * t.light);
    let color = color.lerp_to_gamma(chosen, on_t);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, color);
    ring_focus(ui, t, &response, rect, radius);
    response
}

/// A one-line text field of `width`, with `hint` in it while it is empty.
pub fn field(
    ui: &mut Ui,
    t: &PanelTheme,
    id: Id,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let stroke = if ui.memory(|m| m.has_focus(id)) {
        Stroke::new(t.px(1.5), t.accent)
    } else {
        Stroke::NONE
    };
    let font = body_font(t);
    TextEdit::singleline(text)
        .id(id)
        .hint_text(RichText::new(hint).font(font.clone()).color(t.muted))
        .font(font)
        .text_color(t.heading)
        .desired_width(width)
        .min_size(Vec2::new(width, t.px(ACTION_HEIGHT)))
        .align(Align2::LEFT_CENTER)
        .frame(
            Frame::new()
                .fill(t.step)
                .stroke(stroke)
                .corner_radius(t.px(CONTROL_RADIUS))
                .inner_margin(margin(t, GAP_L, 0.0)),
        )
        .show(ui)
        .response
        .response
}
