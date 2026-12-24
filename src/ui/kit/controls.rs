//! The panels' controls: chips, switches, buttons and the search field. A control that cannot be
//! used takes no clicks and has a neutral fill with muted text, selected or not.

use egui::emath::GuiRounding;
use egui::{
    Align2, Color32, CursorIcon, Frame, Id, Painter, Pos2, Rect, Response, RichText, Sense, Stroke,
    TextEdit, Ui, Vec2,
};

use super::super::panel_theme::PanelTheme;
use super::super::widgets::lerp;
use super::super::with_alpha;
use super::{
    body_font, control_font, fill_accent, margin, raised, ACTION_HEIGHT, CONTROL_HEIGHT,
    CONTROL_RADIUS, GAP_L, GAP_M, GAP_S,
};

/// How long a control takes to show that it is hovered, pressed or selected, in seconds.
pub const EASE: f32 = 0.12;

/// Side of the icon on an icon button.
const ICON: f32 = 17.0;
/// Side of the icon in front of a button's text.
const LEAD_ICON: f32 = 20.0;
const MIN_CHIP: f32 = 64.0;
const SWITCH: Vec2 = Vec2::new(40.0, 24.0);
const KNOB_RADIUS: f32 = 9.0;

/// Paints an icon filling the rect.
pub type PaintIcon<'a> = &'a dyn Fn(&Painter, Rect, Color32);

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

/// How far a control is lit up under the pointer: not at all at rest, fully when hovered and
/// halfway while it is pressed.
fn lit(ui: &Ui, response: &Response, enabled: bool) -> f32 {
    let target = if !enabled || !response.hovered() {
        0.0
    } else if response.is_pointer_button_down_on() {
        0.5
    } else {
        1.0
    };
    let id = response.id.with("lit");
    ui.ctx().animate_value_with_time(id, target, EASE)
}

/// An opacity of 255 between `rest` and `hot`, by `lit`.
fn glow(rest: u8, hot: u8, lit: f32) -> u8 {
    lerp(f32::from(rest), f32::from(hot), lit).round() as u8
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
    let lit = lit(ui, &response, enabled);
    let on_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("on"), on, EASE);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = if enabled {
        painter.extend(raised(t, rect, radius, t.lit(t.control, lit)));
        let on = with_alpha(t.lit_accent(t.accent, lit), on_t);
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
    response
}

/// A label with an on/off switch at the right of a cell `width` wide; the whole cell is
/// clickable, and the caller flips the setting when it is clicked.
pub fn switch_cell(
    ui: &mut Ui,
    t: &PanelTheme,
    label: &str,
    on: bool,
    enabled: bool,
    width: f32,
) -> Response {
    let (rect, response) = hit(ui, Vec2::new(width, t.px(CONTROL_HEIGHT)), enabled);
    let lit = lit(ui, &response, enabled);
    let on_t = ui.ctx().animate_bool_with_time(response.id, on, EASE);
    let painter = ui.painter();
    let size = SWITCH * t.scale;
    let place = Align2::RIGHT_CENTER.align_size_within_rect(size, rect);
    let radius = size.y / 2.0;
    let (text, knob) = if enabled {
        let track = t.switch_track(lit);
        painter.rect_filled(place, radius, track);
        if on_t > 0.0 {
            let mut painter = painter.clone();
            painter.multiply_opacity(on_t);
            fill_accent(&painter, t, place, radius, lit);
        }
        let knob = t.switch_knob().lerp_to_gamma(t.on_accent, on_t);
        (t.text.lerp_to_gamma(t.heading, lit), knob)
    } else {
        let track = t.disabled_fill(on);
        painter.rect_filled(place, radius, track);
        let text = t.disabled_text();
        (text, text.lerp_to_gamma(track, 0.4))
    };
    painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        body_font(t),
        text,
    );
    let x = place.left() + size.y / 2.0 + on_t * (size.x - size.y);
    painter.circle_filled(Pos2::new(x, place.center().y), t.px(KNOB_RADIUS), knob);
    response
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
    icon: Option<PaintIcon<'_>>,
    text: &str,
    enabled: bool,
) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), control_font(t), Color32::PLACEHOLDER);
    let pad = t.px(GAP_L);
    let lead = icon.map_or(0.0, |_| t.px(LEAD_ICON + GAP_S));
    let size = Vec2::new(2.0 * pad + lead + galley.size().x, t.px(ACTION_HEIGHT));
    let (rect, response) = hit(ui, size, enabled);
    let lit = lit(ui, &response, enabled);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = match (emphasis, enabled) {
        (Emphasis::Quiet, true) => {
            painter.rect_filled(rect, radius, t.layer(glow(0, 14, lit)));
            t.heading
        }
        (Emphasis::Quiet, false) => t.disabled_text(),
        (_, false) => {
            let fill = t.disabled_fill(emphasis == Emphasis::Primary);
            painter.rect_filled(rect, radius, fill);
            t.disabled_text()
        }
        (Emphasis::Primary, true) => {
            fill_accent(painter, t, rect, radius, lit);
            t.on_accent
        }
        (Emphasis::Secondary, true) => {
            painter.extend(raised(t, rect, radius, t.lit(t.control, lit)));
            t.heading
        }
    };
    let left = rect.left_center() + Vec2::new(pad, 0.0);
    if let Some(icon) = icon {
        let side = Vec2::splat(t.px(LEAD_ICON));
        icon(painter, Align2::LEFT_CENTER.anchor_size(left, side), color);
    }
    let text = Align2::LEFT_CENTER.anchor_size(left + Vec2::new(lead, 0.0), galley.size());
    painter.galley(text.min, galley, color);
    response
}

/// A round button with only an icon, laid over `rect`; `on` while what it opens is showing.
pub fn icon_button(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    id: Id,
    icon: PaintIcon<'_>,
    on: bool,
    enabled: bool,
) -> Response {
    let response = hit_at(ui, rect, id, enabled);
    let lit = lit(ui, &response, enabled);
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), on, EASE);
    let rest = t.layer(glow(0, 22, lit));
    let fill = rest.lerp_to_gamma(t.wash(glow(44, 60, lit)), on_t);
    let color = if enabled {
        t.text.lerp_to_gamma(t.heading, lit.max(on_t))
    } else {
        t.disabled_text()
    };
    let painter = ui.painter();
    painter.circle_filled(rect.center(), rect.height() / 2.0, fill);
    let side = Vec2::splat(t.px(ICON));
    icon(painter, Rect::from_center_size(rect.center(), side), color);
    response
}

/// A small square button that changes a value by a step or sets it, laid over `rect`.
pub fn nudge(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    id: Id,
    icon: PaintIcon<'_>,
    enabled: bool,
) -> Response {
    let response = hit_at(ui, rect, id, enabled);
    let lit = lit(ui, &response, enabled);
    let painter = ui.painter();
    let radius = t.px(CONTROL_RADIUS);
    let color = if enabled {
        painter.extend(raised(t, rect, radius, t.lit(t.control, lit)));
        t.heading
    } else {
        painter.rect_filled(rect, radius, t.disabled_fill(false));
        t.disabled_text()
    };
    let side = Vec2::splat(t.px(ICON));
    icon(painter, Rect::from_center_size(rect.center(), side), color);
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
                .fill(t.control)
                .stroke(stroke)
                .corner_radius(t.px(CONTROL_RADIUS))
                .inner_margin(margin(t, GAP_L, 0.0)),
        )
        .show(ui)
        .response
        .response
}

/// Paints strokes between points on a grid of 20 over `rect`.
fn paint_strokes(painter: &Painter, rect: Rect, color: Color32, lines: &[[[f32; 2]; 2]]) {
    let u = rect.width() / 20.0;
    let stroke = Stroke::new((1.6 * u).max(1.0), color);
    for line in lines {
        painter.line_segment(line.map(|p| rect.min + Vec2::from(p) * u), stroke);
    }
}

pub fn paint_cross(painter: &Painter, rect: Rect, color: Color32) {
    let lines = [[[5.5, 5.5], [14.5, 14.5]], [[5.5, 14.5], [14.5, 5.5]]];
    paint_strokes(painter, rect, color, &lines);
}

pub fn paint_minus(painter: &Painter, rect: Rect, color: Color32) {
    paint_strokes(painter, rect, color, &[[[4.5, 10.0], [15.5, 10.0]]]);
}

pub fn paint_plus(painter: &Painter, rect: Rect, color: Color32) {
    let lines = [[[4.5, 10.0], [15.5, 10.0]], [[10.0, 4.5], [10.0, 15.5]]];
    paint_strokes(painter, rect, color, &lines);
}
