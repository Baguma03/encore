//! The panels' controls: chips, segments, switches, buttons and the search field, and the caps of
//! the keys that do the same. A control that cannot be used takes no clicks and has a neutral fill
//! with muted text, selected or not.

use egui::emath::GuiRounding;
use egui::epaint::RectShape;
use egui::{
    Align2, Color32, CursorIcon, FontId, Frame, Id, Painter, Pos2, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextEdit, TextureHandle, Ui, Vec2,
};

use super::super::panel_theme::PanelTheme;
use super::super::scheme::{mix, Ink};
use super::super::widgets::{lerp, paint_seek_bar, seek_input, SeekBarOutput};
use super::super::{font_light, with_alpha, ArtView};
use super::surface::crop;
use super::{
    body_font, control_font, fill_accent, margin, raised, shadow, wrapping, Icon, ACTION_HEIGHT,
    CARD_RADIUS, CONTROL_HEIGHT, CONTROL_RADIUS, GAP_L, GAP_M, GAP_S,
};
use crate::art::ArtTextures;

/// How long a control takes to show that it is hovered, pressed or selected, in seconds.
pub const EASE: f32 = 0.12;

/// How far a pressed control goes from its level in dark panels, the level of the lists being 1:
/// below that of the card and of the base, so that it still stands out from both.
const PRESS_DEPTH: f32 = 1.6;
/// How much a press changes what the pointer lights up, in dark and in light panels. It darkens in
/// both, and so does the pointer in light ones.
const PRESS_LIGHT: [f32; 2] = [-0.6, 0.6];
/// How deep the track of segments is let into a card, a list being 1 deep. Half as much when it
/// cannot be used.
const TRACK_DEPTH: f32 = 1.6;

/// Side of an icon, on a button and in front of a text alike.
pub const ICON: f32 = 18.0;
const MIN_CHIP: f32 = 64.0;
/// Height of an entry of a sidebar, and in a low one.
pub const NAV_HEIGHT: f32 = 40.0;
pub const NAV_LOW: f32 = 36.0;
const SWITCH: Vec2 = Vec2::new(40.0, 24.0);
/// Room between the edge of a track and the segment or knob in it.
const INSET: f32 = 3.0;
/// Room between a control and the ring around it while it has the keyboard, and the ring's
/// thickness.
const FOCUS_GAP: f32 = 2.0;
const FOCUS_STROKE: f32 = 1.5;
/// Size of the text on a key cap, the cap's height, which is its least width too, the room beside
/// its text, its corner radius and the room at both sides of what joins two caps.
const CAP_TEXT: f32 = 13.0;
const CAP: f32 = 21.0;
const CAP_PAD: f32 = 5.0;
const CAP_RADIUS: f32 = 4.0;
const CAP_GAP: f32 = 4.0;
/// Opacity of a key cap's outline.
const CAP_OUTLINE: f32 = 0.45;
/// Side of the icon on a play button, relative to the button's, and the size of the button while
/// it is pressed.
const PLAY_ICON: f32 = 0.525;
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
/// Corner radius of a tile, and opacity of its fill in dark and in light panels: so faint that it
/// and the panel look like one surface.
const TILE_RADIUS: f32 = 16.0;
const TILE_FILL: [f32; 2] = [0.04, 0.36];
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
/// Opacity of 255 of a large cover's shadow, in dark and in light panels.
const COVER_SHADOW: [f32; 2] = [110.0, 60.0];
/// Side of the note in place of a large cover, relative to the cover's.
const LARGE_NOTE: f32 = 0.16;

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
    /// The fill of a control on its level. In dark panels a press takes it further down than the
    /// pointer takes it up.
    fn fill(self, t: &PanelTheme) -> Color32 {
        let sunk = PRESS_DEPTH * self.press * (1.0 - t.light);
        let light = lerp(self.hover, self.light(t), t.light);
        mix(t.recess, t.lit(t.control, light), sunk)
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
        painter.extend(raised(t, rect, radius, touch.fill(t)));
        let on = with_alpha(t.lit_accent(t.accent, touch.light(t)), on_t);
        painter.rect_filled(rect, radius, on);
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
    let depth = if enabled {
        TRACK_DEPTH
    } else {
        TRACK_DEPTH / 2.0
    };
    let fill = mix(t.recess, t.card, depth);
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
    let lights: Vec<f32> = responses
        .iter()
        .map(|r| touch(ui, r, enabled).light(t))
        .collect();

    // The filled segment slides from one option to the next.
    let at = ui
        .ctx()
        .animate_value_with_time(id.with("at"), selected as f32, EASE);
    let radius = radius - inset;
    let painter = ui.painter();
    for (i, (segment, &lit)) in segments.iter().zip(&lights).enumerate() {
        if i != selected {
            painter.rect_filled(*segment, radius, t.layer(glow(0, 16, lit)));
        }
    }
    let before = segments.get(at.floor() as usize);
    let after = segments.get(at.ceil() as usize);
    if let Some((before, after)) = before.zip(after) {
        let place = before.lerp_towards(after, at.fract());
        let fill = if enabled {
            let lit = lights.get(selected).copied().unwrap_or(0.0);
            t.lit_accent(t.accent, lit)
        } else {
            t.disabled_fill(true)
        };
        painter.rect_filled(place, radius, fill);
    }
    for (i, (text, segment)) in options.iter().zip(&segments).enumerate() {
        let color = if enabled {
            let covered = (1.0 - (at - i as f32).abs()).max(0.0);
            let rest = t.body.lerp_to_gamma(t.heading, lights[i].min(1.0));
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

/// Paints a switch over `rect`, which `response` is for, as far along as it has eased, and `lit`
/// up by the pointer.
pub(super) fn paint_switch(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    response: &Response,
    on: bool,
    enabled: bool,
    lit: f32,
) {
    let on_t = ui.ctx().animate_bool_with_time(response.id, on, EASE);
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    let knob = if enabled {
        painter.rect_filled(rect, radius, t.switch_track(lit));
        if on_t > 0.0 {
            let mut painter = painter.clone();
            painter.multiply_opacity(on_t);
            fill_accent(&painter, t, rect, radius, lit);
        }
        t.switch_knob().lerp_to_gamma(t.on_accent, on_t)
    } else {
        let track = t.disabled_fill(on);
        painter.rect_filled(rect, radius, track);
        t.disabled_text().lerp_to_gamma(track, 0.4)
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
            fill_accent(painter, t, rect, radius, touch.light(t));
            t.on_accent
        }
        (Emphasis::Secondary, true) => {
            painter.extend(raised(t, rect, radius, touch.fill(t)));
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
    /// Only the icon shows; the label is a tooltip.
    pub icon_only: bool,
    /// [`NAV_HEIGHT`] or [`NAV_LOW`].
    pub height: f32,
}

/// Draws `item` as a row as wide as the sidebar has room for, which is filled only while it is on or
/// under the pointer.
pub fn nav_item(ui: &mut Ui, t: &PanelTheme, item: &NavItem<'_>) -> Response {
    let enabled = item.blocked.is_none();
    let size = Vec2::new(ui.available_width(), t.px(item.height));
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
            fill_accent(&painter, t, rect, radius, touch.light(t));
        }
        let rest = t.text.lerp_to_gamma(t.heading, touch.hover);
        rest.lerp_to_gamma(t.on_accent, on_t)
    } else {
        t.disabled_text()
    };
    if item.icon_only {
        item.icon.paint(painter, icon_place(t, rect), color);
    } else {
        let left = rect.left_center() + Vec2::new(t.px(GAP_M), 0.0);
        let side = Vec2::splat(t.px(ICON));
        let icon = Align2::LEFT_CENTER.anchor_size(left, side);
        item.icon.paint(painter, icon, color);
        let at = icon.right_center() + Vec2::new(t.px(GAP_M), 0.0);
        let font = control_font(t);
        painter.text(at, Align2::LEFT_CENTER, item.label, font, color);
    }
    ring_focus(ui, t, &response, rect, radius);
    match (item.icon_only, item.blocked) {
        (false, None) => response,
        (false, Some(why)) => response.on_hover_text(why),
        (true, None) => response.on_hover_text(item.label),
        (true, Some(why)) => response.on_hover_text(format!("{}\n{why}", item.label)),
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

/// The fill of a tile, a faint step lighter than the panel that it lies on.
pub(super) fn tile_fill(t: &PanelTheme) -> Color32 {
    let [dark, light] = TILE_FILL;
    with_alpha(t.heading, dark).lerp_to_gamma(with_alpha(t.card, light), t.light)
}

/// Paints a tile over `rect`, on a floating bar.
pub fn paint_tile(painter: &Painter, t: &PanelTheme, rect: Rect) {
    painter.rect_filled(rect, t.px(TILE_RADIUS), tile_fill(t));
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
        fill_accent(painter, t, disc, side / 2.0, touch.light(t));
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
    // One grey pixel stands for a cover that a song does not have; its small copy is larger.
    let cover = cover.filter(|art| art.cover.size() != [1, 1]);
    paint_thumb(painter, t, rect, cover.map(|art| &art.small));
}

/// As [`paint_cover`], from the `picture` of a song that has no other art loaded.
pub fn paint_thumb(painter: &Painter, t: &PanelTheme, rect: Rect, picture: Option<&TextureHandle>) {
    let radius = t.px(COVER_RADIUS);
    if !paint_picture(painter, rect, radius, picture) {
        painter.rect_filled(rect, radius, t.layer(14));
        Icon::Song.paint(painter, icon_place(t, rect), t.muted);
    }
}

/// Paints the cover of `art` large over the square `rect`, with its cross-fade from the song
/// before, or a large note for a song without one.
pub fn paint_large_cover(painter: &Painter, t: &PanelTheme, rect: Rect, art: &ArtView<'_>) {
    let radius = t.px(CARD_RADIUS);
    let [dark, light] = COVER_SHADOW;
    let alpha = lerp(dark, light, t.light).round() as u8;
    painter.add(shadow(t, 10.0, 24.0, alpha).as_shape(rect, radius));
    let paint = |painter: &Painter, art: Option<&ArtTextures>| {
        if !paint_picture(painter, rect, radius, art.map(|art| &art.cover)) {
            painter.extend(raised(t, rect, radius, t.card));
            let side = Vec2::splat((LARGE_NOTE * rect.width()).round_ui());
            let place = Rect::from_center_size(rect.center(), side);
            Icon::Song.paint(painter, place, t.muted);
        }
    };
    let previous = art.previous.filter(|_| art.fade < 1.0);
    let mut painter = painter.clone();
    if previous.is_some() {
        paint(&painter, previous);
        painter.multiply_opacity(art.fade);
    }
    paint(&painter, art.current);
}

/// Paints `picture` over `rect`, cropped to its shape, and returns whether there is one.
fn paint_picture(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    picture: Option<&TextureHandle>,
) -> bool {
    // One grey pixel stands for a cover that a song does not have.
    let Some(picture) = picture.filter(|picture| picture.size() != [1, 1]) else {
        return false;
    };
    let uv = crop(picture.size_vec2(), rect.size());
    let shape = RectShape::filled(rect, radius, Color32::WHITE);
    painter.add(shape.with_texture(picture.id(), uv));
    true
}

/// A square button that floats over the display, laid over `rect`. It never has the keyboard.
pub fn floating_button(ui: &Ui, t: &PanelTheme, rect: Rect, id: Id, icon: Icon) -> Response {
    let response = point(ui.interact(rect, id, Sense::CLICK), true);
    let touch = touch(ui, &response, true);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    painter.add(shadow(t, 2.0, 12.0, 110).as_shape(rect, radius));
    painter.extend(raised(t, rect, radius, touch.fill(t)));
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
        painter.extend(raised(t, rect, radius, touch.fill(t)));
        t.heading
    } else {
        painter.rect_filled(rect, radius, t.disabled_fill(false));
        t.disabled_text()
    };
    icon.paint(painter, icon_place(t, rect), color);
    ring_focus(ui, t, &response, rect, radius);
    response
}

/// Monospace, or for arrows the proportional font, whose arrows are larger.
fn cap_font(t: &PanelTheme, text: &str) -> FontId {
    if text.chars().all(|c| ('\u{2190}'..='\u{21ff}').contains(&c)) {
        font_light(t.px(CAP_TEXT))
    } else {
        FontId::monospace(t.px(CAP_TEXT))
    }
}

/// Paints the outlined cap of the key named `text`, its left edge on `left_center`; returns its
/// width.
pub fn paint_key_cap(painter: &Painter, t: &PanelTheme, text: &str, left_center: Pos2) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), cap_font(t, text), t.text);
    let width = (galley.size().x + 2.0 * t.px(CAP_PAD)).max(t.px(CAP));
    let size = Vec2::new(width, t.px(CAP));
    let cap = Align2::LEFT_CENTER.anchor_size(left_center, size);
    let radius = t.px(CAP_RADIUS);
    // A whole outline would stand out more than what the key does.
    let stroke = Stroke::new(t.px(1.0), with_alpha(t.outline, CAP_OUTLINE));
    painter.rect(cap, radius, t.control, stroke, StrokeKind::Inside);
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
                .fill(t.control)
                .stroke(stroke)
                .corner_radius(t.px(CONTROL_RADIUS))
                .inner_margin(margin(t, GAP_L, 0.0)),
        )
        .show(ui)
        .response
        .response
}
