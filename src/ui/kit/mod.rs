//! What the panels are built from: sizes, text, sections, cards and rows here, buttons and other
//! controls in `controls.rs`, the icons in `icons.rs`, the logo in `logo.rs`, and what their
//! surfaces are made of in `surface.rs`. `sheet.rs` shows all of it in one picture. The sizes are
//! those of a 1920×1080 window; whatever draws with one passes it through [`PanelTheme::px`] once.

mod controls;
mod glass;
mod icons;
mod logo;
#[cfg(test)]
mod sheet;
mod surface;

use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Align2, Color32, FontId, Frame, Galley, Label, Layout, Margin, Mesh, Painter, Pos2,
    Rangef, Rect, Response, RichText, Sense, Shape, Ui, UiBuilder, Vec2,
};

pub use controls::*;
pub use glass::Glass;
#[cfg(test)]
pub use glass::{headless::Screen, Pane};
pub use icons::Icon;
pub use logo::*;
#[cfg(test)]
pub use sheet::Script;
pub use surface::*;

use super::panel_theme::PanelTheme;
use super::widgets::{ease, lerp};
use super::{font_bold, font_light};

/// Text sizes: the one thing that a page is about, bold, and the line below it; a panel's title,
/// bold; the headings of a page's sections, bold; the lines of a song in a [`lyrics_well`]; the
/// labels of controls and the headings of cards, bold; everything else; and hints and other side
/// notes.
const LEAD: f32 = 30.0;
const LEAD_LINE: f32 = 18.0;
/// Size of a song's title and of its artist on the card of the current song, and on others.
const SONG: [f32; 2] = [19.0, BODY];
const OTHER_SONG: [f32; 2] = [16.0, SMALL];
const TITLE: f32 = 22.0;
const SECTION: f32 = 16.0;
const LINE: f32 = 15.0;
const CONTROL: f32 = 14.0;
const BODY: f32 = 14.0;
const SMALL: f32 = 12.5;
/// Size of a time that is set, bold.
const TIME: f32 = 26.0;
/// Width that every digit of a [`TimeText`] has at least, as a share of the text's size: that of
/// the widest, in the light font and in the bold one.
const DIGIT: [f32; 2] = [0.62, 0.68];

/// Height of a floating bar, whose ends are round.
pub const BAR_HEIGHT: f32 = 64.0;

/// Corner radii: of a window and of each of its panels, of a floating bar, of a card and of a
/// control.
pub const WINDOW_RADIUS: f32 = 20.0;
pub const BAR_RADIUS: f32 = BAR_HEIGHT / 2.0;
pub const CARD_RADIUS: f32 = 14.0;
pub const CONTROL_RADIUS: f32 = 12.0;

/// Gaps: between controls that belong together, between rows and cards, between columns and
/// inside a card, and between groups and inside a panel.
pub const GAP_S: f32 = 8.0;
pub const GAP_M: f32 = 12.0;
pub const GAP_L: f32 = 16.0;
pub const GAP_XL: f32 = 24.0;

/// Room between the edge of a page of sections and its contents, and between its columns.
pub const PAGE_PAD: f32 = 40.0;
pub const COLUMN_GAP: f32 = 72.0;
/// The least and the most room between two sections of a page.
const SECTION_GAPS: [f32; 2] = [28.0, 48.0];
/// Width of the column of icons, which is the side of a section's icon, and the room between it and
/// the texts.
const ICON_COLUMN: f32 = 20.0;
const ICON_GAP: f32 = 10.0;

/// Heights of a control, of a panel's main buttons and of the one main button of a page.
pub const CONTROL_HEIGHT: f32 = 30.0;
pub const ACTION_HEIGHT: f32 = 38.0;
pub const MAIN_HEIGHT: f32 = 48.0;

/// How far a [`lyrics_well`] reaches beyond the column that its texts keep to, its corner radius,
/// and the height over which lines fade towards an end with more beyond it.
pub const WELL_REACH: f32 = 20.0;
const WELL_RADIUS: f32 = 18.0;
const WELL_FADE: f32 = 56.0;

/// Room between the edge of a list or text box and its contents.
const WELL_PAD: f32 = 4.0;
/// Width of the labels of facts, with the room after them, and the room above and below a fact.
const FACT_LABEL: f32 = 124.0;
const FACT_PAD: f32 = 6.0;
/// Heights of a setting's row, and the gap between its label and its quiet line in a full one. On a
/// page the two are close, so that they stay apart from the rows above and below.
const PAGE_ROW: f32 = 42.0;
/// Least width of a row on a page that has the reason beside its label.
const NOTE_BESIDE: f32 = 240.0;
const FULL_ROW: f32 = 56.0;
const LABEL_GAP: f32 = 2.0;
/// Most width of the text of an empty state, and the sides of its disc and of the icon on it.
const EMPTY_WIDTH: f32 = 360.0;
const EMPTY_DISC: f32 = 72.0;
const EMPTY_ICON: f32 = 32.0;

pub fn lead_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(LEAD))
}

pub fn lead_line_font(t: &PanelTheme) -> FontId {
    font_light(t.px(LEAD_LINE))
}

/// The fonts of a song's title and of its artist on its card, which is the `main` one or beside it.
pub fn song_fonts(t: &PanelTheme, main: bool) -> [FontId; 2] {
    let [title, artist] = if main { SONG } else { OTHER_SONG };
    [font_bold(t.px(title)), font_light(t.px(artist))]
}

pub fn title_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(TITLE))
}

fn section_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(SECTION))
}

/// The font of a song's line, which is `bold` where it stands out.
pub fn line_font(t: &PanelTheme, bold: bool) -> FontId {
    let font = if bold { font_bold } else { font_light };
    font(t.px(LINE))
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

pub fn small_bold_font(t: &PanelTheme) -> FontId {
    font_bold(t.px(SMALL))
}

/// The size of [`body_font`] in monospace, for LRC text and the times beside it.
pub fn mono_font(t: &PanelTheme) -> FontId {
    FontId::monospace(t.px(BODY))
}

/// Quiet text in `font`: hints, notes and other text beside the point.
pub fn muted(t: &PanelTheme, text: &str, font: FontId) -> RichText {
    RichText::new(text).font(font).color(t.muted)
}

/// A time such as `0:41` on one line. Its digits all take the same width, so that the time keeps
/// its place as it changes.
pub struct TimeText {
    galley: Arc<Galley>,
    size: Vec2,
}

impl TimeText {
    pub fn new(painter: &Painter, t: &PanelTheme, text: &str, color: Color32) -> Self {
        Self::with(painter, text, body_font(t), DIGIT[0], color)
    }

    /// A time that is set, large and bold, or with this `share` of that size.
    pub fn large(
        painter: &Painter,
        t: &PanelTheme,
        text: &str,
        color: Color32,
        share: f32,
    ) -> Self {
        Self::with(
            painter,
            text,
            font_bold(t.px(TIME) * share),
            DIGIT[1],
            color,
        )
    }

    /// The `text` in `font`, whose widest digit is this `digit` wide.
    fn with(painter: &Painter, text: &str, font: FontId, digit: f32, color: Color32) -> Self {
        // Glyphs are drawn on whole pixels, so only whole widths keep each in its place.
        let pixel = painter.pixels_per_point();
        let whole = |width: f32| (width * pixel).ceil() / pixel;
        let mut job = LayoutJob::default();
        let mut width = 0.0;
        // Where the text has got to, short of the room on the right of its last digit.
        let mut end = 0.0;
        for (i, c) in text.char_indices() {
            let own = painter.fonts_mut(|fonts| fonts.glyph_width(&font, c));
            let wide = whole(if c.is_ascii_digit() {
                digit * font.size
            } else {
                own
            });
            let left = width + (wide - own) / 2.0;
            let format = TextFormat::simple(font.clone(), color);
            job.append(&text[i..i + c.len_utf8()], left - end, format);
            end = left + own;
            width += wide;
        }
        let galley = painter.layout_job(job);
        let size = Vec2::new(width, galley.size().y);
        Self { galley, size }
    }

    pub fn width(&self) -> f32 {
        self.size.x
    }

    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Paints the time at the right end of `place`, half way down.
    pub fn paint(self, painter: &Painter, place: Rect) {
        let at = Align2::RIGHT_CENTER.align_size_within_rect(self.size, place);
        painter.galley(at.min, self.galley, Color32::PLACEHOLDER);
    }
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
    let base = material.base(ui.ctx(), t, shown.response.rect, WINDOW_RADIUS);
    ui.painter().set(under, base);
    shown.inner
}

/// Room between the edge of a card and its contents.
pub fn card_inset(t: &PanelTheme) -> f32 {
    margin(t, GAP_L, GAP_L).topf()
}

/// A raised rounded box for one group of a dialog. With `bottom`, it reaches down at least that
/// far.
pub fn card<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    bottom: Option<f32>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let under = ui.painter().add(Shape::Noop);
    let margin = margin(t, GAP_L, GAP_L);
    let shown = Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(bottom) = bottom {
            // Nothing to fill when the card starts below that.
            let room = bottom - margin.bottomf() - ui.max_rect().top();
            ui.set_min_height(room.max(0.0));
        }
        ui.spacing_mut().item_spacing.y = t.px(GAP_M);
        contents(ui)
    });
    let fill = resting(t, shown.response.rect, t.px(CARD_RADIUS));
    ui.painter().set(under, fill);
    shown.inner
}

/// Heading of a card, in sentence case.
pub fn heading(ui: &mut Ui, t: &PanelTheme, text: &str) {
    let text = RichText::new(text).font(control_font(t)).color(t.heading);
    ui.add(Label::new(text).selectable(false));
}

/// Heading of a section of a page: `icon` at the left edge of the page's icons and `title` at that
/// of its texts, which everything below it has too. Returns where the heading is.
pub fn section(ui: &mut Ui, t: &PanelTheme, icon: Icon, title: &str) -> Rect {
    let side = t.px(ICON_COLUMN);
    let size = Vec2::new(ui.available_width(), side);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let place = Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(side), rect);
    icon.paint(painter, place, t.heading);
    let at = rect.left_center() + Vec2::new(label_inset(t), 0.0);
    painter.text(at, Align2::LEFT_CENTER, title, section_font(t), t.heading);
    ui.add_space(t.px(GAP_S));
    rect
}

/// Height of the heading of a [`section`], with the room below it.
pub fn section_height(t: &PanelTheme) -> f32 {
    t.px(ICON_COLUMN) + t.px(GAP_S)
}

/// The room between the sections of each column of a page that is `room` high, given how high the
/// sections are. It grows with the page. All columns end level where they can; otherwise each grows
/// by itself, and the lower ones end higher.
pub fn section_gaps<const N: usize>(t: &PanelTheme, room: f32, columns: [&[f32]; N]) -> [f32; N] {
    let [least, most] = SECTION_GAPS.map(|gap| t.px(gap));
    let sizes = columns.map(|sections| {
        let gaps = sections.len().saturating_sub(1) as f32;
        (sections.iter().sum::<f32>(), gaps)
    });
    // The lowest and the highest place at which every column can end.
    let ends = |gap: f32| sizes.map(|(height, gaps)| height + gaps * gap);
    let first = ends(least).into_iter().fold(0.0, f32::max);
    let last = ends(most).into_iter().fold(f32::INFINITY, f32::min);
    let end = if first <= last {
        room.clamp(first, last)
    } else {
        room
    };
    sizes.map(|(height, gaps)| {
        ((end - height) / gaps.max(1.0))
            .clamp(least, most)
            .round_ui()
    })
}

/// Draws `contents` in a column of their own that begins at the left edge of the page's texts.
pub fn beside_icons<R>(ui: &mut Ui, t: &PanelTheme, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let mut place = ui.available_rect_before_wrap();
    place.min.x += label_inset(t);
    let layout = Layout::top_down(Align::Min);
    let child = UiBuilder::new().max_rect(place).layout(layout);
    ui.scope_builder(child, contents).inner
}

/// The width that [`beside_icons`] has in a column `width` wide.
pub fn text_width(t: &PanelTheme, width: f32) -> f32 {
    width - label_inset(t)
}

/// The frame of a list or a text box, a faint step lighter than what it lies on.
pub fn well(t: &PanelTheme) -> Frame {
    Frame::new()
        .fill(t.step)
        .corner_radius(t.px(CONTROL_RADIUS))
        .inner_margin(margin(t, WELL_PAD, WELL_PAD))
}

/// Paints a [`well`] over `rect`, for what is drawn by hand.
pub fn fill_well(painter: &Painter, t: &PanelTheme, rect: Rect) {
    let well = well(t);
    painter.add(well.paint(rect - well.inner_margin));
}

/// The one inset area that a page may have, for a song's lines: `contents` over `rect`, a faint
/// step lighter than the page, with the cover of `material` in it and a thin edge. Its texts keep
/// to the column that everything else on the page has, so the area reaches [`WELL_REACH`] beyond
/// that.
pub fn lyrics_well<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    material: &Material<'_>,
    rect: Rect,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let radius = t.px(WELL_RADIUS);
    ui.painter().rect_filled(rect, radius, t.step);
    ui.painter().extend(material.breath(t, rect));
    ui.painter().add(accent_edge(t, rect, radius));
    let mut inside = ui.new_child(UiBuilder::new().id_salt("lyrics-well").max_rect(rect));
    inside.shrink_clip_rect(rect);
    contents(&mut inside)
}

/// How clearly the lines of a list in a [`lyrics_well`] show: they fade towards its upper and its
/// lower end where there is more to scroll to.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    view: Rect,
    reach: f32,
    /// How much of the fade there is at the upper and at the lower end.
    ends: [f32; 2],
}

impl Fade {
    /// For a list `height` high that is scrolled by `offset` in the room `view`.
    pub fn new(t: &PanelTheme, view: Rect, offset: f32, height: f32) -> Self {
        let reach = t.px(WELL_FADE).min(view.height() / 3.0);
        let below = height - view.height() - offset;
        let ends = [offset, below].map(|more| (more / reach).clamp(0.0, 1.0));
        Self { view, reach, ends }
    }

    /// The opacity at the height `y` on the screen.
    pub fn at(&self, y: f32) -> f32 {
        let away = [y - self.view.top(), self.view.bottom() - y];
        let share = |i: usize| {
            lerp(
                1.0,
                ease((away[i] / self.reach).clamp(0.0, 1.0)),
                self.ends[i],
            )
        };
        share(0) * share(1)
    }

    /// Paints an upright line at `x`, `width` thick, over the part of `ys` that shows.
    pub fn line(&self, painter: &Painter, x: f32, ys: Rangef, width: f32, color: Color32) {
        const STEPS: usize = 8;
        let pixel = painter.pixels_per_point();
        let width = (width * pixel).round().max(1.0) / pixel;
        let left = ((x - width / 2.0) * pixel).round() / pixel;
        let (top, bottom) = (self.view.top(), self.view.bottom());
        let steps = (0..=STEPS).map(|i| self.reach * i as f32 / STEPS as f32);
        let near = steps.clone().map(|step| top + step);
        let far = steps.rev().map(|step| bottom - step);
        let shown = Rangef::new(ys.min.max(top), ys.max.min(bottom));
        if shown.min >= shown.max {
            return;
        }
        let between = near.chain(far).filter(|y| shown.min < *y && *y < shown.max);
        let mut mesh = Mesh::default();
        for y in std::iter::once(shown.min).chain(between).chain([shown.max]) {
            let color = color.gamma_multiply(self.at(y));
            let next = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(left, y), color);
            mesh.colored_vertex(Pos2::new(left + width, y), color);
            if next > 0 {
                mesh.add_triangle(next - 2, next - 1, next);
                mesh.add_triangle(next - 1, next, next + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
    }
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

/// A fact: its label, and its value beside it, which wraps and can be selected.
pub fn fact(ui: &mut Ui, t: &PanelTheme, label: &str, value: &str) {
    ui.add_space(t.px(FACT_PAD));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let label = muted(t, label, body_font(t));
        ui.scope(|ui| {
            ui.set_width(t.px(FACT_LABEL));
            ui.add(Label::new(label).selectable(false));
        });
        let value = RichText::new(value).font(body_font(t)).color(t.text);
        ui.add(Label::new(value).wrap());
    });
    ui.add_space(t.px(FACT_PAD));
}

/// Height of a [`fact`] with this `value` in a column `width` wide.
pub fn fact_height(ui: &Ui, t: &PanelTheme, value: &str, width: f32) -> f32 {
    let room = width - t.px(FACT_LABEL);
    let value = ui
        .painter()
        .layout(value.to_owned(), body_font(t), t.text, room);
    value.size().y + 2.0 * t.px(FACT_PAD)
}

/// What a page shows while it has nothing: what is missing, and in `hint` what to do about it, in
/// the middle of a space `height` high. With `action` it has a button that says so; returns whether
/// that is clicked.
pub fn empty_state(
    ui: &mut Ui,
    t: &PanelTheme,
    height: f32,
    icon: Icon,
    title: &str,
    hint: &str,
    action: Option<&str>,
) -> bool {
    let width = ui.available_width();
    let text = |text: &str, font, color| {
        let most = width.min(t.px(EMPTY_WIDTH));
        let mut job = LayoutJob::simple(text.to_owned(), font, color, most);
        job.halign = Align::Center;
        ui.painter().layout_job(job)
    };
    let title = text(title, title_font(t), t.heading);
    let hint = text(hint, body_font(t), t.body);
    let disc = Vec2::splat(t.px(EMPTY_DISC));
    let (near, far) = (t.px(GAP_S), t.px(GAP_XL));
    let texts = title.size().y + near + hint.size().y;
    let button_height = action.map_or(0.0, |_| far + t.px(ACTION_HEIGHT));
    let least = disc.y + far + texts + button_height;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height.max(least)), Sense::hover());
    let middle = rect.center().x;
    let mut top = (rect.center().y - least / 2.0).round_ui();
    let place = Align2::CENTER_TOP.anchor_size(Pos2::new(middle, top), disc);
    ui.painter().add(resting(t, place, disc.y / 2.0));
    let place = Rect::from_center_size(place.center(), Vec2::splat(t.px(EMPTY_ICON)));
    icon.paint(ui.painter(), place, t.muted);
    top += disc.y + far;
    for (galley, gap) in [(title, near), (hint, far)] {
        let below = galley.size().y + gap;
        let at = Pos2::new(middle, top);
        ui.painter().galley(at, galley, Color32::PLACEHOLDER);
        top += below;
    }
    let Some(action) = action else {
        return false;
    };
    let place = Rect::from_x_y_ranges(rect.x_range(), top..=top + t.px(ACTION_HEIGHT));
    let layout = Layout::top_down(Align::Center);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
    button(&mut ui, t, Emphasis::Secondary, None, action, true).clicked()
}

/// How much room the row of a setting takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    /// One line, on a page; the hint is a tooltip. Why the setting cannot be used is at the end of
    /// the line, or below the label, where there is room for all of it.
    Page,
    /// The hint is a quiet line below the label.
    Full,
}

/// What the row of a setting says about it.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    pub icon: Icon,
    pub label: &'a str,
    pub hint: Option<&'a str>,
    /// Why the setting cannot be used, shown in place of the hint, or `None` when it can.
    pub blocked: Option<&'a str>,
    pub density: Density,
}

impl<'a> Setting<'a> {
    pub fn full(icon: Icon, label: &'a str, hint: &'a str) -> Self {
        Self {
            icon,
            label,
            hint: Some(hint),
            blocked: None,
            density: Density::Full,
        }
    }

    pub fn on_page(icon: Icon, label: &'a str, hint: &'a str) -> Self {
        Self {
            density: Density::Page,
            ..Self::full(icon, label, hint)
        }
    }

    pub fn blocked(self, blocked: Option<&'a str>) -> Self {
        Self { blocked, ..self }
    }

    pub fn height(&self, t: &PanelTheme) -> f32 {
        t.px(match self.density {
            Density::Page => PAGE_ROW,
            Density::Full => FULL_ROW,
        })
    }

    fn label_font(&self, t: &PanelTheme) -> FontId {
        match self.density {
            Density::Page => body_font(t),
            Density::Full => control_font(t),
        }
    }

    /// The hint, or why the setting cannot be used.
    fn note(&self) -> Option<&'a str> {
        self.blocked.or(self.hint)
    }

    /// The tooltip of a row that does not show the whole note.
    fn tooltip(&self, response: Response, shown: bool) -> Response {
        match self.note().filter(|_| !shown) {
            Some(note) => response.on_hover_text(note),
            None => response,
        }
    }

    /// Paints the icon, the label and the quiet line at the left of `rect`, `lit` up by a pointer.
    /// Returns whether the whole note is there to read.
    fn paint(&self, ui: &Ui, t: &PanelTheme, rect: Rect, lit: f32) -> bool {
        let painter = ui.painter();
        let (icon, label) = if self.blocked.is_some() {
            (t.disabled_text(), t.disabled_text())
        } else {
            let lift = |color: Color32| color.lerp_to_gamma(t.heading, lit);
            (lift(t.body), lift(t.text))
        };
        let middle = rect.left_center() + Vec2::new(t.px(ICON_COLUMN) / 2.0, 0.0);
        let place = Rect::from_center_size(middle, Vec2::splat(t.px(ICON)));
        self.icon.paint(painter, place, icon);

        let left = rect.left() + label_inset(t);
        let line = |text: &str, font, color| {
            let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
            job.wrap = TextWrapping::truncate_at_width((rect.right() - left).max(0.0));
            painter.layout_job(job)
        };
        let note = match self.density {
            Density::Page => self.blocked,
            Density::Full => self.note(),
        };
        let mut note = note.map(|note| line(note, small_font(t), t.muted));
        let whole = note.as_ref().is_some_and(|note| !note.elided);
        let mut lines = vec![(line(self.label, self.label_font(t), label), label)];
        if self.density == Density::Page {
            // A part of the reason would say too little.
            note = note.filter(|_| whole);
            let end = left + lines[0].0.size().x + t.px(GAP_L);
            // In a narrow row it is always below, so that such rows side by side are alike.
            let wide = rect.width() >= t.px(NOTE_BESIDE);
            let beside = |note: &mut Arc<Galley>| wide && end + note.size().x <= rect.right();
            if let Some(note) = note.take_if(beside) {
                let place = Align2::RIGHT_CENTER.align_size_within_rect(note.size(), rect);
                painter.galley(place.min, note, t.muted);
            }
        }
        lines.extend(note.map(|note| (note, t.muted)));
        let gap = match self.density {
            Density::Full => t.px(LABEL_GAP),
            Density::Page => 0.0,
        };
        let height = lines.iter().map(|(l, _)| l.size().y + gap).sum::<f32>() - gap;
        let mut top = rect.center().y - height / 2.0;
        for (galley, color) in lines {
            let below = galley.size().y + gap;
            painter.galley(Pos2::new(left, top), galley, color);
            top += below;
        }
        whole
    }
}

/// From the left edge of the icons to that of the texts.
fn label_inset(t: &PanelTheme) -> f32 {
    t.px(ICON_COLUMN) + t.px(ICON_GAP)
}

/// Rows of settings that belong together, one below the other.
pub fn settings<R>(ui: &mut Ui, rows: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        rows(ui)
    })
    .inner
}

/// The row of a setting: its icon and label, and `control`, which is `width` wide, at the right.
/// Where there is no room beside the label the control goes below it, in a column from the label's
/// left edge to the end of the row.
pub fn setting_row<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    setting: &Setting<'_>,
    width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let gaps = Vec2::splat(t.px(GAP_S));
    let room = ui.available_width();
    let label = setting.label.to_owned();
    let painter = ui.painter();
    let label = painter.layout_no_wrap(label, setting.label_font(t), Color32::PLACEHOLDER);
    let below = label_inset(t) + label.size().x + t.px(GAP_M) + width > room;
    let size = Vec2::new(room, setting.height(t));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let mut label = rect;
    let result = if below {
        let result = beside_icons(ui, t, |ui| {
            ui.spacing_mut().item_spacing = gaps;
            control(ui)
        });
        ui.add_space(t.px(GAP_M));
        result
    } else {
        let place = rect.with_min_x(rect.right() - width);
        label.max.x = place.left() - t.px(GAP_M);
        let layout = Layout::left_to_right(Align::Center);
        let place = place.round_ui();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
        ui.spacing_mut().item_spacing = gaps;
        control(&mut ui)
    };
    let whole = setting.paint(ui, t, label, 0.0);
    // A blocked setting says why wherever the pointer is; a hint must not cover the control.
    if setting.blocked.is_some() {
        label = rect.with_max_y(ui.min_rect().bottom());
    }
    let label = ui.interact(label, response.id.with("label"), Sense::hover());
    setting.tooltip(label, whole);
    result
}

/// The row of a setting that is on or off. The whole row takes the click, and the caller flips the
/// setting; one that is blocked takes none.
pub fn switch_row(ui: &mut Ui, t: &PanelTheme, setting: &Setting<'_>, on: bool) -> Response {
    let enabled = setting.blocked.is_none();
    let size = Vec2::new(ui.available_width(), setting.height(t));
    let (rect, response) = hit(ui, size, enabled);
    let touch = touch(ui, &response, enabled);
    let switch = Align2::RIGHT_CENTER.align_size_within_rect(switch_size(t), rect);
    let place = rect.with_max_x(switch.left() - t.px(GAP_M));
    let whole = setting.paint(ui, t, place, touch.light(t).min(1.0));
    paint_switch(ui, t, switch, &response, on, enabled, touch);
    setting.tooltip(response, whole)
}

#[cfg(test)]
mod tests {
    use egui::epaint::ClippedShape;
    use egui::{Event, Id, RawInput};

    use super::super::scheme::{contrast, luminance, Scheme};
    use super::controls::{break_words, WORD_HEIGHT, WORD_PAD};
    use super::*;

    /// What `draw` leaves on a screen of its own once its animations are over.
    fn shapes(draw: impl FnMut(&mut Ui)) -> Vec<Shape> {
        shapes_after(vec![], draw)
    }

    /// As [`shapes`], after `events`, and with the tooltips that they open.
    fn shapes_after(events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) -> Vec<Shape> {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let mut shapes = vec![];
        let events = std::iter::once(vec![]).chain([events]);
        for (frame, events) in events.chain(vec![vec![]; 3]).enumerate() {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4000.0))),
                // Long enough for animations and tooltips, and short enough for a press to last.
                time: Some(0.25 * frame as f64),
                events,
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
        let covers = covers.into_iter().map(|c| Some((Scheme::from_art(c), c)));
        let looks = covers.chain([None]).flat_map(|cover| {
            let cover = cover.as_ref().map(|(scheme, lead)| (scheme, *lead));
            [false, true].map(|light| PanelTheme::new(cover, light, window))
        });
        looks.collect()
    }

    /// Every text of `shapes` with its colour and what it is on: the fills under it, on a card.
    fn inks(t: &PanelTheme, shapes: &[Shape]) -> Vec<(Color32, Color32)> {
        let mut inks = vec![];
        for (i, shape) in shapes.iter().enumerate() {
            let Shape::Text(text) = shape else {
                continue;
            };
            let at = text.visual_bounding_rect().center();
            let under = shapes[..i].iter().fold(t.card, |under, shape| match shape {
                Shape::Rect(r) if r.rect.contains(at) => under.blend(r.fill),
                _ => under,
            });
            inks.push((text_color(text), under));
        }
        inks
    }

    type Draw = fn(&mut Ui, &PanelTheme);

    /// Where the tests put a control that is laid over a rectangle.
    const PLACE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(60.0, 40.0));

    /// An entry of a sidebar with its label.
    fn nav(ui: &mut Ui, t: &PanelTheme, on: bool, enabled: bool) -> Response {
        let item = NavItem {
            icon: Icon::About,
            label: "Right",
            on,
            blocked: (!enabled).then_some("Why"),
            names: 1.0,
            height: NAV_HEIGHT,
        };
        nav_item(ui, t, &item)
    }

    #[test]
    fn disabled_controls_are_drawn_readable() {
        let controls: [Draw; 8] = [
            |ui, t| drop(chip(ui, t, "Right", true, false)),
            |ui, t| drop(chip(ui, t, "Right", false, false)),
            |ui, t| drop(segmented(ui, t, &["Left", "Right"], 1, false)),
            |ui, t| drop(button(ui, t, Emphasis::Primary, None, "Save", false)),
            |ui, t| drop(button(ui, t, Emphasis::Secondary, None, "Search", false)),
            |ui, t| drop(button(ui, t, Emphasis::Quiet, None, "Add", false)),
            |ui, t| {
                let setting = Setting::full(Icon::Motion, "Motion", "Hint");
                switch_row(ui, t, &setting.blocked(Some("Why")), true);
            },
            |ui, t| drop(nav(ui, t, false, false)),
        ];
        for t in looks() {
            for (i, draw) in controls.into_iter().enumerate() {
                let inks = inks(&t, &shapes(|ui| draw(ui, &t)));
                assert!(!inks.is_empty(), "{i}");
                for (text, fill) in inks {
                    assert!(
                        fill.is_opaque() && text.is_opaque(),
                        "{i} {fill:?} {text:?}"
                    );
                    assert!(contrast(text, fill) >= 3.0, "{i} {fill:?} {text:?}");
                    assert_ne!(fill, t.accent, "{i}");
                }
            }
        }
    }

    #[test]
    fn a_tile_is_a_faint_step_lighter_and_its_texts_are_readable() {
        for t in looks() {
            for under in [t.base, t.foot] {
                let fill = under.blend(t.step);
                // It is lighter, by a step that one has to look for.
                assert!(luminance(fill) > luminance(under), "{under:?} {fill:?}");
                let step = contrast(fill, under);
                assert!((1.02..=1.12).contains(&step), "{} {step}", t.light);
                for (text, least) in [
                    (t.heading, 7.0),
                    (t.body, 4.5),
                    (t.accent, 4.5),
                    (t.muted, 3.5),
                ] {
                    let ratio = contrast(text, fill);
                    assert!(ratio >= least, "{} {text:?} {fill:?} {ratio}", t.light);
                }
            }
        }
    }

    #[test]
    fn keys_stand_out_from_a_panel_and_are_readable() {
        let place = Rect::from_min_size(Pos2::new(5.0, 5.0), Vec2::new(58.0, 74.0));
        let draw = |t: &PanelTheme, on: bool, look: KeyLook| {
            let key = DrawnKey {
                name: "K",
                does: on.then_some((Icon::AlbumColours, "Colours")),
                form: KeyForm::Word,
            };
            shapes(|ui| paint_key(ui.painter(), t, place, &key, look))
        };
        for t in looks() {
            for lit in [0.0, 1.0] {
                for pressed in [0.0, 1.0] {
                    let faded = 0.0;
                    let look = KeyLook {
                        lit,
                        faded,
                        pressed,
                    };
                    let inks = inks(&t, &draw(&t, true, look));
                    assert_eq!(inks.len(), 2);
                    for (text, fill) in inks {
                        assert!(contrast(text, fill) >= 4.5, "{lit} {fill:?} {text:?}");
                        assert_eq!(fill == t.lit_accent(-pressed), lit == 1.0);
                        if lit == 0.0 {
                            let step = contrast(fill, t.card);
                            assert!((1.05..=1.65).contains(&step), "{} {step}", t.light);
                        }
                    }
                }
            }
            // A key without a use has no face.
            let filled = |shape: &Shape| matches!(shape, Shape::Rect(r) if r.fill.a() > 0);
            let look = KeyLook::default();
            assert!(!draw(&t, false, look).iter().any(filled));
            assert!(draw(&t, true, look).iter().any(filled));
        }
    }

    #[test]
    fn pills_are_drawn_readable() {
        let place = Rect::from_min_size(Pos2::new(5.0, 5.0), Vec2::new(90.0, 32.0));
        for t in looks() {
            let over = Event::PointerMoved(place.center());
            let states = [(false, false), (false, true), (true, false), (true, true)];
            for (on, hovered) in states {
                let events = if hovered { vec![over.clone()] } else { vec![] };
                let drawn = shapes_after(events, |ui| {
                    pill(ui, &t, place, egui::Id::unique("pill"), "Right", on);
                });
                let (text, fill) = inks(&t, &drawn)[0];
                assert!(contrast(text, fill) >= 4.5, "{on} {fill:?} {text:?}");
                // Softly tinted at most.
                assert!(contrast(t.card, fill) < 1.9, "{on} {fill:?}");
            }
        }
    }

    #[test]
    fn words_are_drawn_readable_and_only_the_chosen_one_is_filled() {
        for t in looks() {
            for several in [false, true] {
                let drawn = shapes(|ui| {
                    let options = ["Left", "Center", "Right"].map(|w| Word::new(w, w == "Right"));
                    words(ui, &t, &options, several);
                });
                let inks = inks(&t, &drawn);
                assert_eq!(inks.len(), 3);
                assert_eq!([inks[0].1, inks[1].1], [t.card; 2]);
                // Softly tinted, and not with the full accent.
                let step = contrast(inks[2].1, t.card);
                assert!((1.1..1.9).contains(&step), "{} {step}", t.light);
                for (text, fill) in inks {
                    assert!(contrast(text, fill) >= 4.5, "{fill:?} {text:?}");
                }
                // A check mark says that more can be chosen.
                let marks = drawn.iter().filter(|s| matches!(s, Shape::Mesh(_)));
                assert_eq!(marks.count(), usize::from(several));
            }
        }
    }

    #[test]
    fn a_word_that_cannot_be_chosen_is_readable_and_says_why() {
        let why = "It was not found";
        for t in looks() {
            let options = [("Left", true), ("Right", false)].map(|(text, enabled)| Word {
                enabled,
                tip: (!enabled).then(|| why.to_owned()),
                ..Word::new(text, text == "Left")
            });
            let mut rects = vec![];
            let draw = |ui: &mut Ui, rects: &mut Vec<Rect>| {
                let shown = words(ui, &t, &options, false);
                *rects = shown.iter().map(|word| word.rect).collect();
                shown.iter().position(|word| word.clicked())
            };
            let rest = shapes(|ui| {
                draw(ui, &mut rects);
            });
            let (text, fill) = inks(&t, &rest)[1];
            assert_eq!((text, fill), (t.disabled_text(), t.card));
            assert!(contrast(text, fill) >= 3.0);
            let over = Event::PointerMoved(rects[1].center());
            let hovered = shapes_after(vec![over], |ui| {
                draw(ui, &mut vec![]);
            });
            let said = |shapes: &[Shape]| {
                shapes
                    .iter()
                    .any(|s| matches!(s, Shape::Text(text) if text.galley.text() == why))
            };
            assert_eq!([said(&rest), said(&hovered)], [false, true]);
            let mut clicked = None;
            click(rects[1].center(), |ui| {
                clicked = clicked.or(draw(ui, &mut vec![]));
            });
            assert_eq!(clicked, None);
        }
    }

    #[test]
    fn a_press_darkens_and_stays_readable() {
        let controls: [Draw; 7] = [
            |ui, t| drop(chip(ui, t, "Right", true, true)),
            |ui, t| drop(chip(ui, t, "Right", false, true)),
            |ui, t| drop(button(ui, t, Emphasis::Secondary, None, "Right", true)),
            |ui, t| drop(button(ui, t, Emphasis::Quiet, None, "Right", true)),
            |ui, t| drop(segmented(ui, t, &["Right", "Left"], 1, true)),
            |ui, t| drop(segmented(ui, t, &["Right", "Left"], 0, true)),
            |ui, t| drop(nav(ui, t, false, true)),
        ];
        let pos = Pos2::new(30.0, 15.0);
        let hovered = vec![Event::PointerMoved(pos)];
        let pressed = Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let pressed = vec![hovered[0].clone(), pressed];
        for t in looks() {
            for (i, draw) in controls.into_iter().enumerate() {
                let ink = |events: &[Event]| {
                    let drawn = shapes_after(events.to_vec(), |ui| draw(ui, &t));
                    let (text, fill) = inks(&t, &drawn)[0];
                    assert!(contrast(text, fill) >= 4.5, "{i} {fill:?} {text:?}");
                    luminance(fill)
                };
                let [rest, hover, press] = [&[][..], &hovered, &pressed].map(ink);
                assert_ne!(rest, hover, "{i}");
                assert!(press < hover, "{i} {hover} {press}");
            }
        }
    }

    #[test]
    fn the_accent_is_lighter_under_the_pointer_and_darker_pressed() {
        let controls: [Draw; 5] = [
            |ui, t| drop(chip(ui, t, "Right", true, true)),
            |ui, t| drop(button(ui, t, Emphasis::Primary, None, "Right", true)),
            |ui, t| drop(main_button(ui, t, "Right", Some("Note"), true)),
            |ui, t| drop(nav(ui, t, true, true)),
            |ui, t| {
                switch_row(
                    ui,
                    t,
                    &Setting::on_page(Icon::Motion, "Right", "Hint"),
                    true,
                );
            },
        ];
        let pos = Pos2::new(30.0, 15.0);
        let hovered = vec![Event::PointerMoved(pos)];
        let pressed = Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let pressed = vec![hovered[0].clone(), pressed];
        for t in looks() {
            for (i, draw) in controls.into_iter().enumerate() {
                for (events, lit) in [(&vec![], 0.0), (&hovered, 1.0), (&pressed, -1.0)] {
                    let drawn = shapes_after(events.clone(), |ui| draw(ui, &t));
                    let filled = drawn.iter().any(
                        |shape| matches!(shape, Shape::Rect(r) if r.fill == t.lit_accent(lit)),
                    );
                    assert!(filled, "{i} {lit}");
                }
            }
        }
    }

    /// Runs `draw` through a click at `pos`.
    fn click(pos: Pos2, mut draw: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let moved = Event::PointerMoved(pos);
        for events in [vec![], vec![moved], vec![button(true)], vec![button(false)]] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, &mut draw).textures_delta.clear();
        }
    }

    /// Whether a click on what `draw` puts at the top left reaches it.
    fn takes_click(draw: impl Fn(&mut Ui) -> Response) -> bool {
        let mut clicked = false;
        click(Pos2::new(20.0, 20.0), |ui| clicked |= draw(ui).clicked());
        clicked
    }

    #[test]
    fn only_enabled_controls_take_clicks() {
        let t = PanelTheme::default();
        let place = PLACE;
        for enabled in [true, false] {
            let id = Id::unique("control");
            let taken = [
                takes_click(|ui| chip(ui, &t, "Right", false, enabled)),
                takes_click(|ui| {
                    let blocked = (!enabled).then_some("Why");
                    let setting = Setting::on_page(Icon::Motion, "Motion", "Hint").blocked(blocked);
                    switch_row(ui, &t, &setting, true)
                }),
                takes_click(|ui| button(ui, &t, Emphasis::Primary, None, "Save", enabled)),
                takes_click(|ui| icon_button(ui, &t, place, id, Icon::Cross, false, enabled)),
                takes_click(|ui| nudge(ui, &t, place, id, Icon::Plus, enabled)),
                takes_click(|ui| main_button(ui, &t, "Export", None, enabled)),
                takes_click(|ui| small_button(ui, &t, place, id, "Cancel", enabled)),
                takes_click(|ui| nav(ui, &t, false, enabled)),
                takes_click(|ui| play_button(ui, &t, place, id, true, enabled)),
                takes_click(|ui| {
                    let button = BarButton {
                        icon: Icon::Next,
                        side: ICON,
                        on: false,
                        enabled,
                    };
                    bar_button(ui, &t, place, id, &button)
                }),
            ];
            assert_eq!(taken, [enabled; 10]);
        }
    }

    const STYLES: [&str; 5] = [
        "Encore Classic",
        "Classic",
        "Vibrant",
        "Blend",
        "Handwritten",
    ];

    fn scaled(scale: f32) -> PanelTheme {
        PanelTheme {
            scale,
            ..PanelTheme::default()
        }
    }

    /// The words of a row drawn in a column.
    struct Row {
        column: Rect,
        /// The places that take clicks.
        rects: Vec<Rect>,
        /// Those of the texts, and whether they are cut off.
        texts: Vec<(Rect, bool)>,
        said: Vec<String>,
        /// Height that was foretold.
        height: f32,
        /// The room that the row takes.
        taken: Rect,
    }

    /// The `options` with those `on` chosen, in a column `width` wide.
    fn row_of(width: f32, t: &PanelTheme, options: &[&str], on: &[usize], several: bool) -> Row {
        let options: Vec<Word> = (options.iter().enumerate())
            .map(|(i, text)| Word::new(*text, on.contains(&i)))
            .collect();
        let (mut column, mut taken) = (Rect::NOTHING, Rect::NOTHING);
        let (mut rects, mut height) = (vec![], 0.0);
        let drawn = shapes(|ui| {
            // Away from the edge of the screen, which cuts off what is beyond it.
            let place = Rect::from_min_size(Pos2::new(50.0, 50.0), Vec2::new(width, 3000.0));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
            column = ui.max_rect();
            height = words_height(&ui, t, &options, width);
            let shown = words(&mut ui, t, &options, several);
            rects = shown.iter().map(|word| word.rect).collect();
            taken = ui.min_rect();
        });
        let texts = drawn.iter().filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        });
        let (texts, said) = texts
            .map(|text| {
                let place = text.galley.rect.translate(text.pos.to_vec2());
                let said = text.galley.text().to_owned();
                ((place, text.galley.elided), said)
            })
            .unzip();
        Row {
            column,
            rects,
            texts,
            said,
            height,
            taken,
        }
    }

    #[test]
    fn words_keep_their_order_and_stay_whole_inside_the_column() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let near = |a: f32, b: f32| (a - b).abs() < 0.6;
            for width in (130..700).step_by(9).map(|w| t.px(w as f32)) {
                for several in [false, true] {
                    for on in [&[0][..], &[4], &[0, 1, 4]] {
                        let row = row_of(width, &t, &STYLES, on, several);
                        let place = format!("{scale} {width} {several} {on:?}");
                        assert_eq!(row.said, STYLES, "{place}");
                        for (text, cut) in &row.texts {
                            assert!(!cut, "{place}");
                            assert!(text.left() > row.column.left() - 0.6, "{place} {text:?}");
                            assert!(text.right() < row.column.right() + 0.6, "{place} {text:?}");
                        }
                        for (i, (rect, (text, _))) in row.rects.iter().zip(&row.texts).enumerate() {
                            assert!(near(rect.height(), t.px(WORD_HEIGHT)), "{place}");
                            let check = if several && on.contains(&i) {
                                22.0
                            } else {
                                0.0
                            };
                            let left = t.px(WORD_PAD) + t.px(check);
                            assert!(near(text.left() - rect.left(), left), "{place}");
                            let right = rect.right() - text.right();
                            assert!((t.px(13.4)..t.px(22.0)).contains(&right), "{place} {right}");
                        }
                        // To the right of the one before it, or at the start of the next line.
                        for pair in row.rects.windows(2) {
                            if pair[1].top() > pair[0].top() {
                                assert!(near(pair[1].top() - pair[0].bottom(), t.px(4.0)));
                                let start = row.column.left() - t.px(WORD_PAD);
                                assert!(near(pair[1].left(), start), "{place}");
                            } else {
                                assert_eq!(pair[1].top(), pair[0].top(), "{place}");
                                assert!(near(pair[1].left() - pair[0].right(), t.px(4.0)));
                            }
                        }
                        if !several {
                            assert!(near(row.height, row.taken.height()), "{place}");
                        }
                        assert!(row.column.expand(0.6).contains_rect(row.taken), "{place}");
                    }
                }
            }
        }
    }

    #[test]
    fn words_that_fit_are_on_one_line_as_wide_as_foretold() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let mut least = 0.0;
            shapes(|ui| least = segmented_width(ui, &t, &STYLES));
            let lines = |width: f32| {
                let row = row_of(width, &t, &STYLES, &[0], false);
                let mut tops: Vec<f32> = row.rects.iter().map(|rect| rect.top()).collect();
                tops.dedup();
                (tops.len(), row.taken.width())
            };
            for width in [least, least + 1.0, 2.0 * least] {
                let (lines, taken) = lines(width);
                assert_eq!(lines, 1, "{scale} {width}");
                assert!((taken - least).abs() < 0.1, "{scale} {taken} {least}");
            }
            assert_eq!(lines(least - 0.5).0, 2, "{scale}");
        }
    }

    #[test]
    fn a_name_wider_than_the_column_is_cut_off() {
        let t = PanelTheme::default();
        let long = "A name that goes on and on ".repeat(5);
        let row = row_of(200.0, &t, &["Figtree", long.trim(), "Caveat"], &[1], false);
        assert_eq!([0, 1, 2].map(|i| row.texts[i].1), [false, true, false]);
        assert!(row
            .texts
            .iter()
            .all(|(text, _)| text.right() < row.column.right() + 0.6));
    }

    #[test]
    fn lines_of_words_are_even_and_the_last_is_never_the_wider_one() {
        // The four words that fit leave none alone.
        assert_eq!(
            break_words(&[100.0, 50.0, 50.0, 40.0, 80.0], 30.0, 350.0),
            [0, 3]
        );
        // As few lines as there can be.
        assert_eq!(break_words(&[50.0; 6], 10.0, 110.0), [0, 2, 4]);
        assert_eq!(break_words(&[50.0; 6], 10.0, 350.0), [0]);
        // One that is wider than the column has a line of its own.
        assert_eq!(break_words(&[50.0, 200.0, 50.0], 10.0, 120.0), [0, 1, 2]);
        assert_eq!(break_words(&[50.0], 10.0, 20.0), [0]);
        for seed in 0..400_u32 {
            let widths: Vec<f32> = (0..2 + seed % 9)
                .map(|i| 30.0 + (seed * 37 + i * i * 53) as f32 % 90.0)
                .collect();
            let starts = break_words(&widths, 32.0, 300.0);
            let line = |i: usize| {
                let end = starts.get(i + 1).copied().unwrap_or(widths.len());
                let words = &widths[starts[i]..end];
                words.iter().sum::<f32>() + 32.0 * (words.len() - 1) as f32
            };
            assert!(starts.is_sorted() && starts[0] == 0, "{seed}");
            assert!((0..starts.len()).all(|i| line(i) <= 300.0), "{seed}");
        }
    }

    #[test]
    fn words_stay_where_they_are_when_another_is_chosen() {
        let t = PanelTheme::default();
        for width in [1000.0, 300.0] {
            let first = row_of(width, &t, &STYLES, &[0], false).rects;
            for chosen in 1..STYLES.len() {
                assert_eq!(row_of(width, &t, &STYLES, &[chosen], false).rects, first);
            }
        }
    }

    #[test]
    fn a_click_chooses_the_word_under_it() {
        let t = PanelTheme::default();
        for width in [1000.0, 300.0] {
            for several in [false, true] {
                let rects = row_of(width, &t, &STYLES, &[2], several).rects;
                for (i, rect) in rects.iter().enumerate() {
                    for enabled in [true, false] {
                        // Next to the edge too, above and below the text.
                        for pos in [rect.center(), rect.left_center() + Vec2::X] {
                            let mut clicked = vec![];
                            click(pos, |ui| {
                                let corner = Pos2::new(50.0, 50.0);
                                let place = Rect::from_min_size(corner, Vec2::new(width, 900.0));
                                let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
                                let options = STYLES.map(|text| Word {
                                    enabled,
                                    ..Word::new(text, text == STYLES[2])
                                });
                                let shown = words(&mut ui, &t, &options, several);
                                let hits = shown.iter().enumerate().filter(|(_, s)| s.clicked());
                                clicked.extend(hits.map(|(i, _)| i));
                            });
                            let expected = if enabled { vec![i] } else { vec![] };
                            assert_eq!(clicked, expected, "{width} {pos:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_pill_slides_to_the_word_that_is_chosen() {
        let t = PanelTheme::default();
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let frame = |time: f64, chosen: usize| {
            let mut rects = vec![];
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let shown = segmented(ui, &t, &["Left", "Right"], chosen, true);
                rects = shown.iter().map(|word| word.rect).collect();
            });
            output.textures_delta.clear();
            let pills = output.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.fill.a() > 0 => Some(r.rect),
                _ => None,
            });
            let pills: Vec<Rect> = pills.collect();
            assert_eq!(pills.len(), 1);
            (pills[0], rects)
        };
        for time in [0.0, 0.5] {
            let (pill, rects) = frame(time, 0);
            assert_eq!(pill, rects[0]);
        }
        frame(1.0, 1);
        let (pill, rects) = frame(1.06, 1);
        assert!(pill.left() > rects[0].left() && pill.left() < rects[1].left());
        let (pill, rects) = frame(1.5, 1);
        assert_eq!(pill, rects[1]);
    }

    #[test]
    fn a_section_has_one_edge_for_icons_and_one_for_texts() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let mut column = Rect::NOTHING;
            let drawn = shapes(|ui| {
                ui.set_max_width(t.px(400.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                column = ui.max_rect();
                section(ui, &t, Icon::Picture, "Picture");
                assert_eq!(ui.min_rect().height(), section_height(&t));
                beside_icons(ui, &t, |ui| {
                    assert_eq!(ui.available_width(), text_width(&t, column.width()));
                    segmented(ui, &t, &STYLES, 0, true);
                    fact(ui, &t, "Size", "1920 × 1080");
                });
                settings(ui, |ui| {
                    switch_row(
                        ui,
                        &t,
                        &Setting::on_page(Icon::Motion, "Motion", "Hint"),
                        true,
                    );
                    let blocked =
                        Setting::on_page(Icon::Clock, "Clock", "Hint").blocked(Some("Why"));
                    switch_row(ui, &t, &blocked, true);
                });
            });
            let (mut lefts, mut icons) = (vec![], vec![]);
            for shape in &drawn {
                match shape {
                    Shape::Text(text) => {
                        let place = text.galley.rect.translate(text.pos.to_vec2());
                        lefts.push((text.galley.text().to_owned(), place.left()));
                    }
                    Shape::Mesh(mesh) => icons.push(mesh.calc_bounds().center().x),
                    _ => {}
                }
            }
            let edge = column.left() + label_inset(&t);
            for name in ["Picture", "Encore Classic", "Size", "Motion", "Clock"] {
                let left = lefts.iter().find(|(text, _)| text == name).expect(name).1;
                assert!((left - edge).abs() < 0.6, "{scale} {name} {left} {edge}");
            }
            let middle = column.left() + t.px(ICON_COLUMN) / 2.0;
            assert_eq!(icons.len(), 3);
            for icon in icons {
                assert!((icon - middle).abs() < t.px(1.6), "{scale} {icon} {middle}");
            }
            // The switches end where the column does, and nothing has a line around or below it.
            let fills = drawn.iter().filter_map(|shape| match shape {
                Shape::Rect(r) if r.fill.a() > 0 => Some(r.rect),
                _ => None,
            });
            let right = fills.clone().map(|r| r.right()).fold(0.0, f32::max);
            assert!((right - column.right()).abs() < 0.1, "{scale} {right}");
            assert!(fills.into_iter().all(|r| r.width() < t.px(150.0)));
        }
    }

    #[test]
    fn columns_of_sections_end_level_where_their_gaps_allow_it() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let px = |heights: &[f32]| -> Vec<f32> { heights.iter().map(|h| t.px(*h)).collect() };
            let end = |heights: &[f32], gap: f32| {
                heights.iter().sum::<f32>() + gap * (heights.len() - 1) as f32
            };
            let limits = SECTION_GAPS.map(|gap| t.px(gap));
            let right = px(&[64.0, 154.0, 154.0]);
            let three = px(&[104.0, 146.0, 104.0]);
            for (room, highest) in [(300.0, 428.0), (440.0, 440.0), (900.0, 450.0)] {
                let gaps = section_gaps(&t, t.px(room), [&three, &right]);
                let ends = [end(&three, gaps[0]), end(&right, gaps[1])];
                assert!((ends[0] - ends[1]).abs() < 0.2, "{room} {ends:?}");
                assert!((ends[0] - t.px(highest)).abs() < 0.5, "{room} {ends:?}");
                for gap in gaps {
                    assert!(gap >= limits[0] && gap <= limits[1], "{room} {gap}");
                }
            }
            // Two low sections cannot reach that far: their gap stays at the limit.
            let two = px(&[104.0, 64.0]);
            assert_eq!(
                section_gaps(&t, t.px(900.0), [&two, &right]),
                [limits[1]; 2]
            );
            let [low, least] = section_gaps(&t, t.px(300.0), [&two, &right]);
            assert_eq!((low, least), (limits[1], limits[0]));
            // One column alone, and one with a single section.
            assert_eq!(section_gaps(&t, t.px(900.0), [&right]), [limits[1]]);
            let one = px(&[200.0]);
            assert_eq!(section_gaps(&t, t.px(100.0), [&two, &one])[0], t.px(32.0));
        }
    }

    /// The height of a row in a column 400 wide, and the place of its control, which is asked to
    /// be `width` wide.
    fn row_with(t: &PanelTheme, setting: &Setting<'_>, width: f32) -> (Rect, Rect) {
        let (mut row, mut control) = (Rect::NOTHING, Rect::NOTHING);
        shapes(|ui| {
            ui.set_max_width(t.px(400.0));
            let shown = ui.scope(|ui| {
                settings(ui, |ui| {
                    setting_row(ui, t, setting, width, |ui| control = ui.max_rect());
                });
            });
            row = shown.response.rect;
        });
        (row, control)
    }

    #[test]
    fn a_setting_has_two_heights_and_its_control_at_the_right() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            for (setting, height) in [
                (Setting::on_page(Icon::Motion, "Motion", "Hint"), PAGE_ROW),
                (Setting::full(Icon::Motion, "Motion", "Hint"), FULL_ROW),
            ] {
                // As long as there is room beside the label.
                for width in [t.px(60.0), t.px(300.0)] {
                    let (row, control) = row_with(&t, &setting, width);
                    assert_eq!(row.height(), t.px(height), "{scale}");
                    assert!((control.right() - row.right()).abs() < 0.1, "{control:?}");
                    assert!((control.width() - width).abs() < 0.1, "{control:?}");
                    assert!(
                        (control.center().y - row.center().y).abs() < 0.6,
                        "{control:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn words_in_a_row_are_level_with_its_label() {
        let t = PanelTheme::default();
        let drawn = shapes(|ui| {
            ui.set_max_width(600.0);
            let options = ["Share", "High"];
            let width = segmented_width(ui, &t, &options);
            let setting = Setting::on_page(Icon::Quality, "Quality", "Hint");
            setting_row(ui, &t, &setting, width, |ui| {
                segmented(ui, &t, &options, 0, true);
            });
        });
        let middles = drawn.iter().filter_map(|shape| match shape {
            Shape::Text(text) => Some(text.pos.y + text.galley.rect.center().y),
            _ => None,
        });
        let middles: Vec<f32> = middles.collect();
        assert_eq!(middles.len(), 3);
        assert!(middles.iter().all(|y| (y - middles[0]).abs() < 0.6));
    }

    #[test]
    fn a_wide_control_goes_below_the_label() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            for (setting, height) in [
                (Setting::on_page(Icon::Style, "Style", "Hint"), PAGE_ROW),
                (Setting::full(Icon::Style, "Style", "Hint"), FULL_ROW),
            ] {
                let (row, control) = row_with(&t, &setting, t.px(330.0));
                assert_eq!(control.top(), row.top() + t.px(height), "{scale}");
                assert_eq!(control.left(), row.left() + label_inset(&t), "{scale}");
                assert!((control.right() - row.right()).abs() < 0.1, "{scale}");
            }
        }
    }

    /// The texts of a setting's row, at rest and with the pointer resting on its label.
    fn texts_of(setting: &Setting<'_>, switch: bool) -> [Vec<String>; 2] {
        let t = PanelTheme::default();
        let on_label = vec![Event::PointerMoved(Pos2::new(60.0, 20.0))];
        [vec![], on_label].map(|events| {
            let drawn = shapes_after(events, |ui| {
                ui.set_max_width(400.0);
                if switch {
                    switch_row(ui, &t, setting, true);
                } else {
                    setting_row(ui, &t, setting, 60.0, |_| ());
                }
            });
            let texts = drawn.iter().filter_map(|shape| match shape {
                Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            texts.collect()
        })
    }

    #[test]
    fn a_blocked_setting_says_why_in_place_of_its_hint() {
        let (hint, why) = ("What it does", "Why it is blocked");
        for switch in [true, false] {
            let full = Setting::full(Icon::Motion, "Motion", hint);
            for (setting, note) in [(full, hint), (full.blocked(Some(why)), why)] {
                // There is nothing more to say in a tooltip.
                assert_eq!(texts_of(&setting, switch), [["Motion", note]; 2]);
            }
            let page = Setting::on_page(Icon::Motion, "Motion", hint);
            let [rest, hovered] = texts_of(&page, switch);
            assert_eq!(rest, ["Motion"]);
            assert_eq!(hovered, ["Motion", hint]);
            let mut said = texts_of(&page.blocked(Some(why)), switch);
            said.iter_mut().for_each(|texts| texts.sort_unstable());
            assert_eq!(said, [["Motion", why]; 2]);
            // A reason that there is no room for is a tooltip.
            let long = format!("{why}, {why}, {why}, {why} and {why}");
            let [rest, hovered] = texts_of(&page.blocked(Some(&long)), switch);
            assert_eq!(rest, ["Motion"]);
            assert_eq!(hovered, ["Motion", &long]);
        }
    }

    #[test]
    fn why_a_setting_is_blocked_is_beside_the_label_or_below_it() {
        let t = PanelTheme::default();
        let why = "Handwritten always uses it";
        let places = |width: f32| {
            let mut row = Rect::NOTHING;
            let drawn = shapes(|ui| {
                ui.set_max_width(width);
                let setting = Setting::on_page(Icon::ArtistBackground, "Artist background", "");
                row = switch_row(ui, &t, &setting.blocked(Some(why)), true).rect;
            });
            let place = |said: &str| {
                let place = drawn.iter().find_map(|shape| match shape {
                    Shape::Text(text) if text.galley.text() == said => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    _ => None,
                });
                place.expect("text")
            };
            (row, place("Artist background"), place(why))
        };
        let (row, label, note) = places(480.0);
        assert!(note.left() > label.right() + GAP_M);
        assert!((note.right() - (row.right() - 40.0 - GAP_M)).abs() < 0.6);
        assert!((note.center().y - label.center().y).abs() < 1.5);
        let (row, label, note) = places(320.0);
        assert!((note.left() - label.left()).abs() < 0.6);
        assert!(note.top() > label.bottom() - 0.6 && row.contains_rect(note.union(label)));
        assert_eq!(row.height(), PAGE_ROW);
    }

    #[test]
    fn a_quiet_line_that_is_cut_off_is_a_tooltip_too() {
        let long = "It reaches further than the row has room for. ".repeat(4);
        let setting = Setting::full(Icon::Motion, "Motion", &long);
        let [rest, hovered] = texts_of(&setting, true);
        assert_eq!((rest.len(), hovered.len()), (2, 3));
    }

    #[test]
    fn every_digit_of_a_time_has_the_same_place() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let place = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(200.0, 40.0));
            for large in [false, true] {
                let cell = t.px([BODY, TIME][usize::from(large)] * DIGIT[usize::from(large)]);
                // How far the middle of each character is from the end of the time, and its width.
                let measure = |time: &str| {
                    let mut width = 0.0;
                    let drawn = shapes(|ui| {
                        let time = if large {
                            TimeText::large(ui.painter(), &t, time, t.text, 1.0)
                        } else {
                            TimeText::new(ui.painter(), &t, time, t.text)
                        };
                        width = time.width();
                        time.paint(ui.painter(), place);
                    });
                    let [Shape::Text(text)] = &drawn[..] else {
                        panic!("one text");
                    };
                    assert_eq!(text.galley.text(), time);
                    let glyphs = text.galley.rows.iter().flat_map(|row| &row.glyphs);
                    let middles = glyphs.map(|glyph| {
                        let digit = glyph.chr.is_ascii_digit();
                        assert!(
                            !digit || glyph.advance_width <= cell + 0.1,
                            "{scale} {glyph:?}"
                        );
                        let middle = text.pos.x + glyph.pos.x + glyph.advance_width / 2.0;
                        place.right() - middle
                    });
                    (middles.collect::<Vec<f32>>(), width)
                };
                let (first, width) = measure("00:00");
                // In the middle of its cell, as near as a whole pixel.
                let same = |a: f32, b: f32| (a - b).abs() < 1.05;
                assert!(same(first[4], cell.ceil() / 2.0));
                for digit in 1..10 {
                    let time = format!("{digit}{digit}:{digit}{digit}");
                    let (middles, own) = measure(&time);
                    assert!((own - width).abs() < 0.01, "{time} {own} {width}");
                    for (a, b) in middles.iter().zip(&first) {
                        assert!(same(*a, *b), "{scale} {time} {a} {b}");
                    }
                    assert_eq!(middles[2], first[2], "the colon of {time}");
                }
                // A shorter time ends in the same place.
                let (short, _) = measure("9:41");
                assert!((short[1] - first[2]).abs() < 0.01);
                for (a, b) in short.iter().rev().zip(first.iter().rev()) {
                    assert!(same(*a, *b), "{scale} {a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_list_fades_only_where_there_is_more_of_it() {
        let t = PanelTheme::default();
        let view = Rect::from_min_size(Pos2::new(0.0, 100.0), Vec2::new(300.0, 300.0));
        let (top, middle, bottom) = (101.0, 250.0, 399.0);
        let at = |offset, height| {
            let fade = Fade::new(&t, view, offset, height);
            [top, middle, bottom].map(|y| fade.at(y))
        };
        assert_eq!(at(0.0, 200.0), [1.0; 3]);
        assert_eq!(at(0.0, 300.0), [1.0; 3]);
        for (offset, ends) in [(0.0, [1.0, 0.0]), (300.0, [0.0, 0.0]), (700.0, [0.0, 1.0])] {
            let [above, inside, below] = at(offset, 1000.0);
            assert_eq!(inside, 1.0);
            assert!((above - ends[0]).abs() < 0.05, "{offset} {above}");
            assert!((below - ends[1]).abs() < 0.05, "{offset} {below}");
        }
        // It comes with the first lines that leave.
        assert!((0.3..0.9).contains(&at(WELL_FADE / 2.0, 1000.0)[0]));
    }

    #[test]
    fn a_line_beside_a_list_keeps_inside_it() {
        let t = PanelTheme::default();
        let view = Rect::from_min_size(Pos2::new(0.0, 100.0), Vec2::new(300.0, 300.0));
        let fade = Fade::new(&t, view, 300.0, 1000.0);
        let line = |ys: Rangef| {
            let drawn = shapes(|ui| fade.line(ui.painter(), 50.0, ys, 3.0, t.accent));
            let mut found = drawn.into_iter().filter_map(|shape| match shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            });
            found.next()
        };
        let long = line(Rangef::new(-500.0, 900.0)).expect("a line");
        let bounds = long.calc_bounds();
        assert_eq!(bounds.y_range(), view.y_range());
        assert_eq!(bounds.width(), 3.0);
        let color = |y: f32| long.vertices.iter().find(|v| v.pos.y == y).unwrap().color;
        assert_eq!([color(100.0), color(400.0)], [Color32::TRANSPARENT; 2]);
        assert!(long.vertices.iter().any(|v| v.color == t.accent));
        let short = line(Rangef::new(240.0, 260.0)).expect("a line");
        assert!(short.vertices.iter().all(|v| v.color == t.accent));
        assert!(line(Rangef::new(500.0, 900.0)).is_none());
    }

    #[test]
    fn a_main_button_has_its_note_where_there_is_room() {
        let t = PanelTheme::default();
        let texts = |width: f32| {
            let drawn = shapes(|ui| {
                ui.set_width(width);
                main_button(ui, &t, "Export 2 clips", Some("about 7.2 MB"), true);
            });
            let text = |shape: &Shape| match shape {
                Shape::Text(text) => Some(text.visual_bounding_rect()),
                _ => None,
            };
            drawn.iter().filter_map(text).collect::<Vec<_>>()
        };
        let [text, note] = texts(480.0)[..] else {
            panic!("two texts");
        };
        assert!((text.center().x - 240.0).abs() < 2.0, "{text:?}");
        assert!(text.right() + GAP_M <= note.left() && note.right() <= 480.0 - GAP_L);
        assert_eq!(texts(240.0).len(), 1);
    }

    #[test]
    fn the_control_with_the_keyboard_has_a_ring() {
        let t = PanelTheme::default();
        let rings = |focus: bool| {
            let drawn = shapes(|ui| {
                let chip = chip(ui, &t, "Right", false, true);
                if focus {
                    chip.request_focus();
                }
            });
            let ring = |s: &&Shape| matches!(s, Shape::Rect(r) if !r.stroke.is_empty());
            drawn.iter().filter(ring).count()
        };
        assert_eq!([rings(false), rings(true)], [0, 1]);
    }

    /// At rest the logo of the navigation has the colour of text, which can be read on the panel.
    #[test]
    fn the_logo_is_as_clear_as_text() {
        for t in looks() {
            let drawn = shapes(|ui| {
                let place = Rect::from_min_size(Pos2::ZERO, Vec2::splat(48.0));
                logo_button(ui, &t, place, Id::unique("logo"), Some("Fold"));
            });
            let mut colors = drawn.iter().flat_map(|shape| match shape {
                Shape::Mesh(mesh) => mesh.vertices.iter().map(|v| v.color).collect(),
                _ => vec![],
            });
            let color = colors.find(|color| *color != Color32::TRANSPARENT);
            assert_eq!(color, Some(t.text));
            assert!(colors.all(|c| c == t.text || c == Color32::TRANSPARENT));
            assert!(
                contrast(t.text, t.card) >= 4.5,
                "{}",
                contrast(t.text, t.card)
            );
        }
    }
}
