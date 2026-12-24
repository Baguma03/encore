//! What the panels are built from: sizes, text, cards and rows here, buttons and other controls
//! in `controls.rs`, and what their surfaces are made of in `surface.rs`. The sizes are those of a
//! 1920×1080 window; whatever draws with one passes it through [`PanelTheme::px`] once.

mod controls;
mod surface;

use egui::{Align2, FontId, Frame, Label, Margin, Painter, Rect, RichText, Sense, Shape, Ui, Vec2};

pub use controls::*;
pub use surface::*;

use super::panel_theme::PanelTheme;
use super::{font_bold, font_light};

/// Text sizes: a panel's title, bold; the labels of controls and the headings of cards, bold;
/// everything else; and hints and other side notes.
const TITLE: f32 = 22.0;
const CONTROL: f32 = 14.0;
const BODY: f32 = 14.0;
const SMALL: f32 = 12.5;

/// Corner radii.
pub const WINDOW_RADIUS: f32 = 20.0;
pub const CARD_RADIUS: f32 = 14.0;
pub const CONTROL_RADIUS: f32 = 12.0;

/// Gaps: between controls that belong together, between rows and cards, between columns and
/// inside a card, and between groups and inside a panel.
pub const GAP_S: f32 = 8.0;
pub const GAP_M: f32 = 12.0;
pub const GAP_L: f32 = 16.0;
pub const GAP_XL: f32 = 24.0;

/// Heights of a control and of a panel's main buttons.
pub const CONTROL_HEIGHT: f32 = 30.0;
pub const ACTION_HEIGHT: f32 = 38.0;

/// Room between the edge of a list or text box and its contents.
const WELL_PAD: f32 = 4.0;
/// Width of the labels in front of rows of controls.
const ROW_LABEL: f32 = 64.0;

pub fn title_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(TITLE))
}

pub fn control_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(CONTROL))
}

pub fn body_font(t: &PanelTheme) -> FontId {
    font_light(t.px(BODY))
}

pub fn small_font(t: &PanelTheme) -> FontId {
    font_light(t.px(SMALL))
}

/// The size of [`body_font`] in monospace, for LRC text and for times that change.
pub fn mono_font(t: &PanelTheme) -> FontId {
    FontId::monospace(t.px(BODY))
}

/// Quiet text in `font`: hints, notes and other text beside the point.
pub fn muted(t: &PanelTheme, text: &str, font: FontId) -> RichText {
    RichText::new(text).font(font).color(t.muted)
}

/// Margins of `x` at the sides and `y` above and below.
pub fn margin(t: &PanelTheme, x: f32, y: f32) -> Margin {
    Margin::from(Vec2::new(t.px(x), t.px(y)))
}

/// Room between the edge of a dialog and its contents.
pub fn window_margin(t: &PanelTheme) -> Margin {
    margin(t, GAP_XL, GAP_XL)
}

/// A dialog's `contents` on its base, made of `material`.
pub fn window<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    material: &Material<'_>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let under = ui.painter().add(Shape::Noop);
    let frame = Frame::new().inner_margin(window_margin(t));
    let shown = frame.show(ui, contents);
    let base = material.base(ui.ctx(), t, shown.response.rect);
    ui.painter().set(under, base);
    shown.inner
}

fn card_margin(t: &PanelTheme) -> Margin {
    margin(t, GAP_L, GAP_L)
}

/// Room between the edge of a card and its contents.
pub fn card_inset(t: &PanelTheme) -> f32 {
    card_margin(t).topf()
}

/// A raised rounded box for one group of a panel. With `bottom`, it reaches down at
/// least that far.
pub fn card<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    bottom: Option<f32>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let under = ui.painter().add(Shape::Noop);
    let shown = Frame::new().inner_margin(card_margin(t)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(bottom) = bottom {
            ui.set_min_height(bottom - card_inset(t) - ui.max_rect().top());
        }
        ui.spacing_mut().item_spacing.y = t.px(GAP_M);
        contents(ui)
    });
    let fill = raised(t, shown.response.rect, t.px(CARD_RADIUS), t.card);
    ui.painter().set(under, Shape::Vec(fill.into()));
    shown.inner
}

/// Heading of a card, in sentence case.
pub fn heading(ui: &mut Ui, t: &PanelTheme, text: &str) {
    let text = RichText::new(text).font(control_font(t)).color(t.heading);
    ui.add(Label::new(text).selectable(false));
}

/// The frame of a list or a text box let into a card.
pub fn well(t: &PanelTheme) -> Frame {
    Frame::new()
        .fill(t.recess)
        .corner_radius(t.px(CONTROL_RADIUS))
        .inner_margin(margin(t, WELL_PAD, WELL_PAD))
}

/// Paints a [`well`] over `rect`, for what is drawn by hand.
pub fn fill_well(painter: &Painter, t: &PanelTheme, rect: Rect) {
    let well = well(t);
    painter.add(well.paint(rect - well.inner_margin));
}

/// Controls side by side that go on in a new line where the next one does not fit.
pub fn wrapping<R>(ui: &mut Ui, t: &PanelTheme, controls: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.set_max_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::splat(t.px(GAP_S));
        ui.horizontal_wrapped(controls).inner
    })
    .inner
}

/// Label of fixed width in front of a row of controls.
pub fn row_label(ui: &mut Ui, t: &PanelTheme, text: &str) {
    let size = Vec2::new(t.px(ROW_LABEL), t.px(CONTROL_HEIGHT));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        body_font(t),
        t.body,
    );
}

/// A label and the controls it names, whose further lines start right of the label.
pub fn row<R>(ui: &mut Ui, t: &PanelTheme, label: &str, controls: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        row_label(ui, t, label);
        wrapping(ui, t, controls)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use egui::epaint::ClippedShape;
    use egui::{Color32, Id, Pos2, RawInput, Rect, Shape};

    use super::super::scheme::{contrast, Scheme};
    use super::*;

    /// What `draw` leaves on a screen of its own once its animations are over.
    fn shapes(mut draw: impl FnMut(&mut Ui)) -> Vec<Shape> {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let mut shapes = vec![];
        for frame in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4000.0))),
                time: Some(f64::from(frame)),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, &mut draw);
            output.textures_delta.clear();
            let drawn = output.shapes.into_iter();
            shapes = drawn.map(|ClippedShape { shape, .. }| shape).collect();
        }
        shapes
    }

    /// The colour a text is painted in.
    fn text_color(text: &egui::epaint::TextShape) -> Color32 {
        match text.galley.job.sections[0].format.color {
            Color32::PLACEHOLDER => text.fallback_color,
            color => color,
        }
    }

    fn looks() -> Vec<PanelTheme> {
        let window = Vec2::new(1920.0, 1080.0);
        let covers = [
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(220, 40, 60),
            Color32::from_rgb(30, 60, 200),
            Color32::from_rgb(250, 220, 40),
            Color32::from_rgb(120, 110, 100),
        ];
        let schemes = covers.map(|c| Some(Scheme::from_art(c)));
        let looks = schemes.into_iter().chain([None]).flat_map(|scheme| {
            [false, true].map(|light| PanelTheme::new(scheme.as_ref(), light, window))
        });
        looks.collect()
    }

    #[test]
    fn disabled_controls_are_drawn_readable() {
        type Draw = fn(&mut Ui, &PanelTheme) -> egui::Response;
        let controls: [Draw; 5] = [
            |ui, t| chip(ui, t, "Right", true, false),
            |ui, t| chip(ui, t, "Right", false, false),
            |ui, t| button(ui, t, Emphasis::Primary, None, "Save", false),
            |ui, t| button(ui, t, Emphasis::Secondary, None, "Search", false),
            |ui, t| button(ui, t, Emphasis::Quiet, None, "Add", false),
        ];
        for t in looks() {
            for (i, draw) in controls.into_iter().enumerate() {
                let drawn = shapes(|ui| {
                    draw(ui, &t);
                });
                let fill = drawn.iter().find_map(|s| match s {
                    Shape::Rect(r) if r.fill != Color32::TRANSPARENT => Some(r.fill),
                    _ => None,
                });
                let text = drawn.iter().find_map(|s| match s {
                    Shape::Text(text) => Some(text_color(text)),
                    _ => None,
                });
                // Without a fill of its own, a control shows the card under it.
                let (fill, text) = (fill.unwrap_or(t.card), text.expect("text"));
                assert!(
                    fill.is_opaque() && text.is_opaque(),
                    "{i} {fill:?} {text:?}"
                );
                assert!(contrast(text, fill) >= 3.0, "{i} {fill:?} {text:?}");
                assert_ne!(fill, t.accent, "{i}");
            }
        }
    }

    /// Whether a click on what `draw` puts at the top left reaches it.
    fn takes_click(draw: impl Fn(&mut Ui) -> egui::Response) -> bool {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let pos = Pos2::new(20.0, 20.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let moved = egui::Event::PointerMoved(pos);
        let mut clicked = false;
        for events in [vec![], vec![moved], vec![button(true)], vec![button(false)]] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| clicked |= draw(ui).clicked());
            output.textures_delta.clear();
        }
        clicked
    }

    #[test]
    fn only_enabled_controls_take_clicks() {
        let t = PanelTheme::default();
        let place = Rect::from_min_size(Pos2::ZERO, Vec2::splat(40.0));
        for enabled in [true, false] {
            let id = Id::unique("control");
            let taken = [
                takes_click(|ui| chip(ui, &t, "Right", false, enabled)),
                takes_click(|ui| switch_cell(ui, &t, "Motion", true, enabled, 200.0)),
                takes_click(|ui| button(ui, &t, Emphasis::Primary, None, "Save", enabled)),
                takes_click(|ui| icon_button(ui, &t, place, id, &paint_cross, false, enabled)),
                takes_click(|ui| nudge(ui, &t, place, id, &paint_plus, enabled)),
            ];
            assert_eq!(taken, [enabled; 5]);
        }
    }

    /// The label's and the chips' rects of a row in `width`, at `scale`.
    fn row_in(width: f32, scale: f32) -> (Rect, Vec<Rect>) {
        let t = PanelTheme {
            scale,
            ..PanelTheme::default()
        };
        let (mut chips, mut place) = (vec![], Rect::NOTHING);
        shapes(|ui| {
            chips.clear();
            ui.set_max_width(width);
            place = ui.max_rect();
            // The gaps around a row do not reach into it.
            ui.spacing_mut().item_spacing.x = t.px(GAP_XL);
            row(ui, &t, "Style", |ui| {
                for name in [
                    "Encore Classic",
                    "Classic",
                    "Vibrant",
                    "Blend",
                    "Handwritten",
                ] {
                    chips.push(chip(ui, &t, name, false, true).rect);
                }
            });
        });
        (place, chips)
    }

    #[test]
    fn a_row_of_chips_wraps_right_of_its_label() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let (place, chips) = row_in(300.0 * scale, scale);
            let left = chips[0].left();
            assert!(left >= place.left() + ROW_LABEL * scale, "{scale}");
            let mut lines = 1;
            for pair in chips.windows(2) {
                let (before, chip) = (pair[0], pair[1]);
                let gap = if chip.top() > before.top() {
                    lines += 1;
                    assert!((chip.left() - left).abs() < 0.5, "{scale} {chip:?}");
                    chip.top() - before.bottom()
                } else {
                    chip.left() - before.right()
                };
                assert!((gap - GAP_S * scale).abs() < 1.0, "{scale} {gap}");
            }
            assert!(lines > 1, "{scale}");
            for chip in &chips {
                assert!(chip.right() <= place.right() + 0.5, "{scale} {chip:?}");
                assert!((chip.height() - CONTROL_HEIGHT * scale).abs() < 1.0);
            }
        }
    }

    #[test]
    fn a_row_of_chips_that_fits_stays_on_one_line() {
        for scale in [1.0, 2.0] {
            let (_, chips) = row_in(800.0 * scale, scale);
            assert!(chips.iter().all(|c| c.top() == chips[0].top()), "{scale}");
        }
    }
}
