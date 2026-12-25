//! Reusable drawing pieces shared between layouts.

use std::f32::consts::TAU;
use std::sync::Arc;

use egui::emath::TSTransform;
use egui::epaint::text::PlacedRow;
use egui::epaint::{Mesh, PathStroke, TextShape};
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Response, Sense, Shape,
    Stroke, Vec2,
};

use super::fit_text;
use super::scheme::Ink;

/// Cubic ease-in-out of `t` in `0.0..=1.0`.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Moves `current` towards `target` with exponential decay at `rate` per second.
pub fn approach(current: f32, target: f32, dt: f32, rate: f32) -> f32 {
    let step = 1.0 - (-rate * dt.max(0.0)).exp();
    let next = current + (target - current) * step;
    if (target - next).abs() < 0.05 {
        target
    } else {
        next
    }
}

/// Eased follower stored in egui memory under `id`; starts at `target` on first use.
/// Requests a repaint while it is still moving.
pub fn smooth_value(ctx: &egui::Context, id: Id, target: f32, rate: f32) -> f32 {
    let dt = ctx.input(|i| i.stable_dt).min(0.1);
    let value = ctx.data_mut(|d| {
        let slot = d.get_temp_mut_or_insert_with(id, || target);
        *slot = approach(*slot, target, dt, rate);
        *slot
    });
    if value != target {
        ctx.request_repaint();
    }
    value
}

/// Opacity multiplier that fades content out within `band` of the top and bottom of `top..bottom`.
pub fn edge_fade(y: f32, top: f32, bottom: f32, band: f32) -> f32 {
    if band <= 0.0 {
        return if (top..=bottom).contains(&y) {
            1.0
        } else {
            0.0
        };
    }
    let from_edge = (y - top).min(bottom - y);
    let t = (from_edge / band).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paints a galley laid out in white, tinted by `color`, softened by overlapping offset copies
/// when `radius` is above half a point.
pub fn paint_blurred_galley(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    color: Color32,
    radius: f32,
) {
    if radius < 0.5 {
        painter.galley_with_override_text_color(pos, galley.clone(), color);
        return;
    }
    const TAPS: usize = 8;
    painter.galley_with_override_text_color(pos, galley.clone(), color.gamma_multiply(0.3));
    for ring in [0.5, 1.0] {
        for k in 0..TAPS {
            let angle = TAU * (k as f32 + ring) / TAPS as f32;
            let offset = Vec2::angled(angle) * radius * ring;
            painter.galley_with_override_text_color(
                pos + offset,
                galley.clone(),
                color.gamma_multiply(0.11),
            );
        }
    }
}

/// Length of the fade at the end of a cut [`Heading`], relative to its font size.
const CUT_FADE: f32 = 2.5;

/// A title or artist on one line, which shrinks to fit down to a smallest size. What is still
/// too long then fades out at the end.
pub struct Heading {
    pub galley: Arc<Galley>,
    /// Font size it came out at.
    pub size: f32,
    /// Widest it may show. A longer text has faded out by there.
    width: f32,
}

impl Heading {
    /// Lays out `text` at `size`, shrunk to fit `width` but not below `min`.
    pub fn new(
        painter: &Painter,
        text: &str,
        font: fn(f32) -> FontId,
        [size, min]: [f32; 2],
        width: f32,
        color: Color32,
    ) -> Self {
        let galley = fit_text(painter, text, font, size, width, color);
        let fitted = galley.job.sections.first();
        let fitted = fitted.map_or(size, |s| s.format.font_id.size);
        if fitted >= min {
            return Self {
                galley,
                size: fitted,
                width,
            };
        }
        let mut galley = painter.layout_no_wrap(text.to_owned(), font(min), color);
        if galley.size().x > width {
            fade_end(Arc::make_mut(&mut galley), width, min * CUT_FADE);
        }
        Self {
            galley,
            size: min,
            width,
        }
    }

    pub fn is_cut(&self) -> bool {
        self.galley.size().x > self.width
    }

    pub fn shown_width(&self) -> f32 {
        self.galley.size().x.min(self.width)
    }

    /// Paints it from its top left at opacity `alpha`.
    pub fn paint(&self, painter: &Painter, pos: Pos2, alpha: f32) {
        let mut clip = painter.clip_rect();
        if self.is_cut() {
            clip.max.x = clip.max.x.min(pos.x + self.width);
        }
        let shape = TextShape::new(pos, Arc::clone(&self.galley), Color32::WHITE);
        painter
            .with_clip_rect(clip)
            .add(shape.with_opacity_factor(alpha));
    }
}

/// Fades the letters of a one-row galley out over the last `soft` before `end`.
fn fade_end(galley: &mut Galley, end: f32, soft: f32) {
    for placed in &mut galley.rows {
        let offset = placed.pos.x;
        for vertex in &mut Arc::make_mut(&mut placed.row).visuals.mesh.vertices {
            let left = end - (offset + vertex.pos.x);
            vertex.color = vertex.color.gamma_multiply((left / soft).clamp(0.0, 1.0));
        }
    }
}

/// A line of text that grows from a small size to its full one, and shrinks back.
pub struct GrowingLine<'a> {
    pub text: &'a str,
    /// Font at the full size.
    pub font: FontId,
    /// The small size, relative to the full one.
    pub small: f32,
    /// Width to wrap at, at the full size. It grows and shrinks with the line.
    pub width: f32,
    /// Alignment on x = 0.
    pub halign: Align,
    /// Whether the sizes in between are laid out too, rather than scaled from the full one.
    pub exact: bool,
}

impl GrowingLine<'_> {
    /// The line in white at `scale`, which goes from `small` to 1.
    ///
    /// Each size a text is laid out at puts letters of its own into the font atlas. So between
    /// the two ends this is the galley of the full size, scaled. egui rounds rows to whole
    /// pixels, which leaves those of the small size up to a pixel off the scaled ones. That
    /// difference fades in towards the small end, so the line reaches either end without a jump.
    pub fn layout(&self, painter: &Painter, scale: f32) -> Arc<Galley> {
        let at = |scale: f32| {
            let font = FontId::new(self.font.size * scale, self.font.family.clone());
            let width = self.width * scale;
            let mut job = LayoutJob::simple(self.text.to_owned(), font, Color32::WHITE, width);
            job.halign = self.halign;
            painter.layout_job(job)
        };
        if self.exact || scale <= self.small || scale >= 1.0 {
            return at(scale);
        }
        let (full, small) = (at(1.0), at(self.small));
        let mut shape = TextShape::new(Pos2::ZERO, Arc::clone(&full), Color32::WHITE);
        shape.transform(TSTransform::from_scaling(scale));
        let mut galley = shape.galley;
        // Rows that hold other words at the small size have no counterpart there.
        let same_rows = full.rows.len() == small.rows.len()
            && full
                .rows
                .iter()
                .zip(&small.rows)
                .all(|(a, b)| a.glyphs.len() == b.glyphs.len());
        if same_rows {
            let shrunk = (1.0 - scale) / (1.0 - self.small);
            let off = |small: f32, full: f32| (small - full * self.small) * shrunk;
            let scaled = Arc::make_mut(&mut galley);
            for ((row, small), full) in scaled.rows.iter_mut().zip(&small.rows).zip(&full.rows) {
                row.pos.x += off(small.pos.x, full.pos.x);
                row.pos.y += off(baseline(small), baseline(full));
            }
            scaled.rect.max.y += off(small.size().y, full.size().y);
        }
        galley
    }
}

/// Height of a row's baseline within its galley.
fn baseline(row: &PlacedRow) -> f32 {
    row.pos.y + row.glyphs.first().map_or(0.0, |glyph| glyph.pos.y)
}

/// Paints a galley laid out in white, tinted by `color`, smeared vertically over `length` as
/// if moving fast; sharp when `length` is below half a point.
pub fn paint_smeared_galley(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    color: Color32,
    length: f32,
) {
    if length < 0.5 {
        painter.galley_with_override_text_color(pos, galley.clone(), color);
        return;
    }
    const TAPS: usize = 5;
    painter.galley_with_override_text_color(pos, galley.clone(), color.gamma_multiply(0.45));
    for k in 0..TAPS {
        let t = k as f32 / (TAPS - 1) as f32 - 0.5;
        painter.galley_with_override_text_color(
            pos + Vec2::new(0.0, t * length),
            galley.clone(),
            color.gamma_multiply(0.18),
        );
    }
}

/// Soft dark halo behind a galley at `pos`: black copies in two rings within `radius`, adding
/// up to roughly `alpha` under the glyphs. Does nothing when `alpha` is zero.
pub fn paint_text_shadow(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    alpha: f32,
    radius: f32,
) {
    paint_text_halo(painter, pos, galley, Color32::BLACK, alpha, radius);
}

/// [`paint_text_shadow`] in any `color`, for example a light one behind dark text.
pub fn paint_text_halo(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    color: Color32,
    alpha: f32,
    radius: f32,
) {
    const TAPS: usize = 8;
    if alpha <= 0.0 {
        return;
    }
    let tap = color.gamma_multiply((alpha / TAPS as f32).clamp(0.0, 1.0));
    for ring in [0.5, 1.0] {
        for k in 0..TAPS {
            let angle = TAU * (k as f32 + ring) / TAPS as f32;
            let offset = Vec2::angled(angle) * radius * ring;
            painter.galley_with_override_text_color(pos + offset, galley.clone(), tap);
        }
    }
}

/// Darkens the edges of `rect`, fading to nothing `inset` inside each edge.
pub fn paint_vignette(painter: &Painter, rect: Rect, inset: Vec2, color: Color32) {
    let inner = rect.shrink2(inset);
    let mut mesh = Mesh::default();
    for p in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ] {
        mesh.colored_vertex(p, color);
    }
    for p in [
        inner.left_top(),
        inner.right_top(),
        inner.right_bottom(),
        inner.left_bottom(),
    ] {
        mesh.colored_vertex(p, Color32::TRANSPARENT);
    }
    for i in 0..4u32 {
        let j = (i + 1) % 4;
        mesh.add_triangle(i, j, 4 + i);
        mesh.add_triangle(j, 4 + j, 4 + i);
    }
    painter.add(Shape::mesh(mesh));
}

/// Soft radial gradient of `color` at the centre fading to transparent at `radius`.
pub fn paint_radial_glow(painter: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    const SEGMENTS: u32 = 64;
    const RINGS: u32 = 8;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for ring in 1..=RINGS {
        let r = ring as f32 / RINGS as f32;
        // Gaussian-like falloff, exactly zero at the rim.
        let strength = (-(r * r) * 3.0).exp() * (1.0 - r);
        let ring_color = color.gamma_multiply(strength);
        for seg in 0..SEGMENTS {
            let dir = Vec2::angled(TAU * seg as f32 / SEGMENTS as f32);
            mesh.colored_vertex(center + dir * radius * r, ring_color);
        }
    }
    let at = |ring: u32, seg: u32| 1 + (ring - 1) * SEGMENTS + seg % SEGMENTS;
    for seg in 0..SEGMENTS {
        mesh.add_triangle(0, at(1, seg), at(1, seg + 1));
        for ring in 1..RINGS {
            mesh.add_triangle(at(ring, seg), at(ring + 1, seg), at(ring + 1, seg + 1));
            mesh.add_triangle(at(ring, seg), at(ring + 1, seg + 1), at(ring, seg + 1));
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Previous,
    Next,
    Play,
    Pause,
    Shuffle,
    Repeat,
}

/// Paints `icon` centred on `center`, fitting a square of side `size`.
pub fn paint_icon(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let half = size / 2.0;
    let p = |x: f32, y: f32| center + Vec2::new(x, y) * half;
    let soft = Stroke::new(size * 0.06, color);
    let tri = |pts: [Pos2; 3]| Shape::convex_polygon(pts.to_vec(), color, soft);
    match icon {
        Icon::Play => {
            painter.add(tri([p(-0.55, -0.8), p(0.85, 0.0), p(-0.55, 0.8)]));
        }
        Icon::Pause => {
            let bar = Vec2::new(0.36, 1.6) * half;
            let r = (bar.x * 0.3).min(255.0) as u8;
            painter.rect_filled(Rect::from_center_size(p(-0.35, 0.0), bar), r, color);
            painter.rect_filled(Rect::from_center_size(p(0.35, 0.0), bar), r, color);
        }
        Icon::Next | Icon::Previous => {
            let s = if icon == Icon::Next { 1.0 } else { -1.0 };
            painter.add(tri([p(-0.95 * s, -0.6), p(0.0, 0.0), p(-0.95 * s, 0.6)]));
            painter.add(tri([p(0.0, -0.6), p(0.95 * s, 0.0), p(0.0, 0.6)]));
        }
        Icon::Shuffle => {
            let stroke = PathStroke::new(size * 0.09, color);
            let y = 0.5;
            painter.line(
                vec![p(-1.0, y), p(-0.4, y), p(0.3, -y), p(0.75, -y)],
                stroke.clone(),
            );
            painter.line(
                vec![p(-1.0, -y), p(-0.4, -y), p(0.3, y), p(0.75, y)],
                stroke,
            );
            for y in [-y, y] {
                painter.add(tri([p(0.65, y - 0.28), p(1.0, y), p(0.65, y + 0.28)]));
            }
        }
        Icon::Repeat => {
            let stroke = PathStroke::new(size * 0.09, color);
            painter.line(
                vec![p(-0.85, 0.15), p(-0.85, -0.45), p(0.6, -0.45)],
                stroke.clone(),
            );
            painter.line(vec![p(0.85, -0.15), p(0.85, 0.45), p(-0.6, 0.45)], stroke);
            painter.add(tri([p(0.55, -0.75), p(0.95, -0.45), p(0.55, -0.15)]));
            painter.add(tri([p(-0.55, 0.15), p(-0.95, 0.45), p(-0.55, 0.75)]));
        }
    }
}

/// Clickable vector icon in `color` with a soft hover halo; `lit` dims the icon when false.
pub fn icon_button(
    ui: &egui::Ui,
    id: Id,
    icon: Icon,
    center: Pos2,
    size: f32,
    lit: bool,
    color: Color32,
) -> Response {
    let hit = Rect::from_center_size(center, Vec2::splat(size * 2.0));
    let response = ui
        .interact(hit, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), response.hovered(), 0.15);
    let pressed = response.is_pointer_button_down_on();
    paint_icon_button(ui.painter(), icon, center, size, lit, color, hover, pressed);
    response
}

/// Paints an [`icon_button`] with hover amount `hover` in `0.0..=1.0`.
#[allow(clippy::too_many_arguments)]
pub fn paint_icon_button(
    painter: &Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    lit: bool,
    color: Color32,
    hover: f32,
    pressed: bool,
) {
    let scale = if pressed { 0.9 } else { 1.0 };
    if hover > 0.0 {
        painter.circle_filled(
            center,
            size * 0.95,
            Color32::from_white_alpha((22.0 * hover) as u8),
        );
    }
    let alpha = if lit {
        lerp(0.88, 1.0, hover)
    } else {
        lerp(0.35, 0.6, hover)
    };
    paint_icon(
        painter,
        icon,
        center,
        size * scale,
        color.gamma_multiply(alpha),
    );
}

pub struct SeekBarOutput {
    /// Fraction to show: the pointer position while scrubbing, otherwise the playback progress.
    pub shown: f32,
    pub scrubbing: bool,
    /// Fraction to seek to, set when a click or drag ends.
    pub seek: Option<f32>,
    /// Hover amount in `0.0..=1.0`, eased.
    pub hover: f32,
}

/// Fraction of `track` at horizontal position `x`, clamped to `0.0..=1.0`.
pub fn fraction_at(track: Rect, x: f32) -> f32 {
    if track.width() <= 0.0 {
        return 0.0;
    }
    ((x - track.left()) / track.width()).clamp(0.0, 1.0)
}

/// Thin rounded progress bar in `ink` that thickens on hover and seeks on click or drag.
pub fn seek_bar(
    ui: &egui::Ui,
    id: Id,
    track: Rect,
    progress: f32,
    enabled: bool,
    ink: &Ink,
) -> SeekBarOutput {
    let pad = Vec2::new(track.height() * 1.5, track.height() * 2.5 + 6.0);
    let bar = seek_input(ui, id, track, pad, progress, enabled);
    paint_seek_bar(ui.painter(), track, bar.shown, bar.hover, ink);
    bar
}

/// Click and drag handling for a seek bar on `track`, sensitive within `pad` around it.
pub fn seek_input(
    ui: &egui::Ui,
    id: Id,
    track: Rect,
    pad: Vec2,
    progress: f32,
    enabled: bool,
) -> SeekBarOutput {
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let response = ui.interact(track.expand2(pad), id, sense);
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    let active = enabled && (response.hovered() || response.dragged());
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), active, 0.15);

    let pointer = response
        .interact_pointer_pos()
        .or_else(|| ui.ctx().pointer_latest_pos());
    let scrubbing = enabled && (response.dragged() || response.is_pointer_button_down_on());
    let released = enabled && (response.clicked() || response.drag_stopped());
    let at_pointer = pointer.map(|p| fraction_at(track, p.x));
    let shown = if scrubbing {
        at_pointer.unwrap_or(progress)
    } else {
        progress
    };

    SeekBarOutput {
        shown,
        scrubbing,
        seek: if released { at_pointer } else { None },
        hover,
    }
}

/// Paints a [`seek_bar`] filled to `shown` with hover amount `hover` in `0.0..=1.0`.
pub fn paint_seek_bar(painter: &Painter, track: Rect, shown: f32, hover: f32, ink: &Ink) {
    let thickness = track.height() * lerp(1.0, 1.5, hover);
    let bar = Rect::from_center_size(track.center(), Vec2::new(track.width(), thickness));
    let radius = (thickness / 2.0).min(255.0) as u8;
    painter.rect_filled(bar, radius, ink.track);
    let filled = Rect::from_min_size(
        bar.min,
        Vec2::new(bar.width() * shown.clamp(0.0, 1.0), thickness),
    );
    painter.rect_filled(
        filled,
        radius,
        ink.text.gamma_multiply(lerp(0.78, 1.0, hover)),
    );
    if hover > 0.0 {
        painter.circle_filled(
            Pos2::new(filled.right(), bar.center().y),
            thickness * 1.3 * hover,
            ink.text,
        );
    }
}

#[cfg(test)]
pub(in crate::ui) mod tests {
    use std::time::Duration;

    use encore::lyrics::{LyricLine, Lyrics, LyricsState};

    use super::*;
    use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting};
    use crate::player::{Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::{display_bold, install_fonts, View};

    const SMALL: f32 = 0.9;
    const HALIGNS: [Align; 3] = [Align::Min, Align::Center, Align::Max];
    /// Font sizes of the active line in windows from small to 4K.
    const SIZES: [f32; 5] = [23.0, 41.3, 64.8, 80.0, 129.6];
    /// Every row has an H, whose foot is flat and on the baseline, at the widths used here.
    const TEXTS: [&str; 3] = [
        "Hold Her Hand",
        "He Had Half a Harbour, Her House Held His Heart, His Hills Had Heard Her Hum",
        "H",
    ];

    fn growing(text: &str, size: f32, width: f32, halign: Align) -> GrowingLine<'_> {
        GrowingLine {
            text,
            font: display_bold(size),
            small: SMALL,
            width,
            halign,
            exact: false,
        }
    }

    /// The galley egui lays out for `line` at `scale`.
    fn exact(line: &GrowingLine, painter: &Painter, scale: f32) -> Arc<Galley> {
        let font = display_bold(line.font.size * scale);
        let text = line.text.to_owned();
        let mut job = LayoutJob::simple(text, font, Color32::WHITE, line.width * scale);
        job.halign = line.halign;
        painter.layout_job(job)
    }

    /// Runs `check` with the bundled fonts for each of the sizes, texts and alignments.
    fn with_lines(check: impl Fn(&Painter, &GrowingLine)) {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for (size, text) in SIZES.iter().flat_map(|s| TEXTS.map(|t| (*s, t))) {
                for halign in HALIGNS {
                    check(ui.painter(), &growing(text, size, size * 14.0, halign));
                }
            }
        });
        output.textures_delta.clear();
    }

    fn letters(galley: &Galley) -> Vec<usize> {
        galley.rows.iter().map(|row| row.glyphs.len()).collect()
    }

    /// Bottom edge of the first H in each row.
    fn feet(galley: &Galley) -> Vec<f32> {
        let foot = |row: &PlacedRow| {
            let letter = row.glyphs.iter().find(|glyph| glyph.chr == 'H');
            let first = letter.expect("an H").first_vertex as usize;
            let corners = &row.visuals.mesh.vertices[first..first + 4];
            row.pos.y + corners.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max)
        };
        galley.rows.iter().map(foot).collect()
    }

    #[test]
    fn a_line_at_either_end_is_laid_out_exactly() {
        with_lines(|painter, line| {
            for scale in [SMALL, 1.0] {
                assert_eq!(line.layout(painter, scale), exact(line, painter, scale));
            }
        });
    }

    #[test]
    fn a_growing_line_wraps_as_at_its_full_size() {
        with_lines(|painter, line| {
            let full = exact(line, painter, 1.0);
            let wraps = line.text.len() > 20;
            assert_eq!(full.rows.len() > 1, wraps);
            for scale in [0.901, 0.93, 0.95, 0.98, 0.999] {
                let galley = line.layout(painter, scale);
                assert_eq!(letters(&galley), letters(&full));
                let width = |galley: &Galley| galley.mesh_bounds.width();
                assert!((width(&galley) - width(&full) * scale).abs() < 0.1);
            }
        });
    }

    #[test]
    fn a_growing_line_reaches_both_ends_without_a_jump() {
        const NEAR: f32 = 1e-5;
        with_lines(|painter, line| {
            for (end, scale) in [(SMALL, SMALL + NEAR), (1.0, 1.0 - NEAR)] {
                let (exact, moving) = (exact(line, painter, end), line.layout(painter, scale));
                let what = format!("{:?} {} at {end}", line.font, line.text);
                assert_eq!(letters(&moving), letters(&exact), "{what}");
                let height = moving.size().y - exact.size().y;
                assert!(height.abs() < 0.1, "{what}: height off by {height}");
                for (moving, exact) in moving.rows.iter().zip(&exact.rows) {
                    // The letters keep their positions in the row, so theirs count scaled.
                    let letter = moving.glyphs[0].pos.y * scale;
                    let off = moving.pos.y + letter - baseline(exact);
                    assert!(off.abs() < 0.1, "{what}: baseline off by {off}");
                    let off = moving.pos.x - exact.pos.x;
                    assert!(off.abs() < 0.1, "{what}: row off by {off}");
                }
                for (moving, exact) in feet(&moving).into_iter().zip(feet(&exact)) {
                    let off = moving - exact;
                    assert!(off.abs() < 0.5, "{what}: foot of the H off by {off}");
                }
            }
        });
    }

    #[test]
    fn a_line_with_other_rows_at_the_small_size_is_drawn_whole() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut found = 0;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let painter = ui.painter();
            for width in 380..510 {
                let line = growing(TEXTS[1], 41.3, width as f32, Align::Center);
                let (full, small) = (exact(&line, painter, 1.0), exact(&line, painter, SMALL));
                if letters(&full) == letters(&small) {
                    continue;
                }
                found += 1;
                for scale in [0.901, 0.95, 0.999] {
                    let galley = line.layout(painter, scale);
                    assert_eq!(letters(&galley), letters(&full), "{width}");
                    assert_eq!(galley.num_vertices, full.num_vertices, "{width}");
                    let bottom = galley.rows.last().expect("a row").rect().bottom();
                    assert!(galley.size().y > bottom - 0.1, "{width}");
                    assert!(
                        (galley.size().y - full.size().y * scale).abs() < 0.1,
                        "{width}"
                    );
                }
            }
        });
        output.textures_delta.clear();
        assert!(
            found > 0,
            "no width breaks the line elsewhere at the small size"
        );
    }

    #[test]
    fn a_growing_line_adds_no_letters_to_the_atlas() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        // Whether a frame with the line at `scale` changes the font texture.
        let adds = |scale: f32, exact: bool| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let line = GrowingLine {
                    exact,
                    ..growing(TEXTS[1], 64.8, 900.0, Align::Center)
                };
                let galley = line.layout(ui.painter(), scale);
                ui.painter().galley(Pos2::ZERO, galley, Color32::WHITE);
            });
            let mut changed = output.textures_delta.set.drain();
            changed.any(|(id, _)| id == egui::TextureId::default())
        };
        assert!(adds(0.91, false), "both ends");
        for scale in [0.92, 0.9371, 0.95, 0.99, 1.0, 0.98, 0.93, SMALL] {
            assert!(!adds(scale, false), "at {scale}");
        }
        assert!(adds(0.95, true), "a size laid out exactly");
    }

    /// Draws lyrics with `paint` for a second in which one line takes over from another, in an
    /// export if `capture`. Counts the texts of a size between the two that were laid out at
    /// that very size, and those that were not.
    pub(in crate::ui) fn sizes_between(
        capture: bool,
        lyrics_flow: LyricsFlow,
        base: f32,
        paint: impl Fn(&egui::Ui, &View),
    ) -> [usize; 2] {
        let song = SongInfo {
            id: 1,
            file: "a.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: None,
            origin: Origin::Mpd,
        };
        let lines = (0..5).map(|i| LyricLine {
            time: Duration::from_secs(i),
            text: TEXTS[i as usize % 3].to_owned(),
        });
        let lyrics = LyricsState::Found(Arc::new(Lyrics::Synced(lines.collect())));
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut counts = [0, 0];
        for frame in 0..60 {
            let time = 1.8 + f64::from(frame) / 60.0;
            let elapsed = Duration::from_secs_f64(time);
            let player = PlayerState::snapshot(song.clone(), elapsed, PlayState::Paused);
            let view = View {
                player: &player,
                art: Default::default(),
                next_cover: None,
                show_clock: !capture,
                lyrics_enabled: true,
                lyrics: lyrics.clone(),
                singers: None,
                notes: None,
                notes_missing: false,
                now: Default::default(),
                capture,
                motion: true,
                artist_bg: false,
                tint: true,
                skip_buttons: false,
                lyrics_align: LyricsAlign::Center,
                lyrics_flow,
                lyrics_writing: LyricsWriting::Ahead,
                sizes: Default::default(),
                up_next_size: 1.0,
            };
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| paint(ui, &view));
            output.textures_delta.clear();
            for clipped in &output.shapes {
                let Shape::Text(text) = &clipped.shape else {
                    continue;
                };
                let job = &text.galley.job;
                let laid_out = ctx.fonts_mut(|fonts| fonts.layout_job((**job).clone()));
                let size = job.sections[0].format.font_id.size;
                if *laid_out != *text.galley {
                    counts[1] += 1;
                } else if size > base * SMALL + 1e-3 && size < base - 1e-3 {
                    counts[0] += 1;
                }
            }
        }
        counts
    }

    #[test]
    fn long_headings_stop_shrinking_and_fade_out() {
        let color = Color32::from_rgb(28, 28, 32);
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let new = |text: &str| {
                Heading::new(
                    ui.painter(),
                    text,
                    display_bold,
                    [100.0, 50.0],
                    800.0,
                    color,
                )
            };
            let short = new("Hello");
            assert_eq!((short.size, short.is_cut()), (100.0, false));
            let shrunk = new("Sweet Dreams Are Made of");
            assert!(shrunk.size < 100.0 && shrunk.size >= 50.0 && !shrunk.is_cut());
            let long = new("Money Trees (feat. Jay Rock) [Remastered Edition]");
            assert_eq!((long.size, long.is_cut()), (50.0, true));
            let row = &long.galley.rows[0].row;
            for v in &row.visuals.mesh.vertices {
                if v.pos.x >= 800.0 {
                    assert_eq!(v.color.a(), 0);
                } else if v.pos.x < 800.0 - 50.0 * CUT_FADE {
                    assert_eq!(v.color, color);
                }
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn ease_endpoints_and_midpoint() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(2.0), 1.0);
    }

    #[test]
    fn approach_converges_and_snaps() {
        let mut v = 0.0;
        for _ in 0..200 {
            v = approach(v, 100.0, 1.0 / 60.0, 8.0);
        }
        assert_eq!(v, 100.0);
        let half = approach(0.0, 100.0, 0.1, 8.0);
        assert!(half > 0.0 && half < 100.0);
        assert_eq!(approach(5.0, 5.0, 0.016, 8.0), 5.0);
    }

    #[test]
    fn edge_fade_profile() {
        assert_eq!(edge_fade(50.0, 0.0, 100.0, 20.0), 1.0);
        assert_eq!(edge_fade(0.0, 0.0, 100.0, 20.0), 0.0);
        assert_eq!(edge_fade(100.0, 0.0, 100.0, 20.0), 0.0);
        assert_eq!(edge_fade(-5.0, 0.0, 100.0, 20.0), 0.0);
        let mid = edge_fade(10.0, 0.0, 100.0, 20.0);
        assert!((mid - 0.5).abs() < 1e-6);
        assert_eq!(edge_fade(10.0, 0.0, 100.0, 0.0), 1.0);
    }

    #[test]
    fn fraction_clamps() {
        let track = Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(200.0, 4.0));
        assert_eq!(fraction_at(track, 50.0), 0.0);
        assert_eq!(fraction_at(track, 200.0), 0.5);
        assert_eq!(fraction_at(track, 400.0), 1.0);
        assert_eq!(
            fraction_at(Rect::from_min_size(Pos2::ZERO, Vec2::ZERO), 1.0),
            0.0
        );
    }
}
