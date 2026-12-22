//! Layout in which the album art fills the screen's full height and dissolves into its own
//! colours: the picture stays sharp and lets go gradually, uncovering a colour field made from the
//! same cover. The title and artist sit in the bottom-right corner with the lyrics above them.

use std::sync::Arc;

use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Galley, Id, Painter, Pos2, Rect, Sense, Shape, TextureId, Vec2};
use encore::lyrics::{Lyrics, LyricsState};

use super::backdrop::paint_grain;
use super::classic::square_uv;
use super::flowing_lyrics::paint_lyrics;
use super::scheme::{ensure_contrast, keep_white_contrast, luminance, mix, Ink, Scheme};
use super::up_next::{self, UpNext};
use super::vibrant;
use super::widgets::{ease, lerp, paint_seek_bar, paint_text_halo, seek_input, Heading};
use super::{display_bold, display_light, with_alpha, View};
use crate::art::ArtTextures;
use crate::config::{LyricsAlign, LyricsFlow};
use crate::export::Aspect;
use crate::layout::LayoutSpec;
use crate::player::Command;

pub static LAYOUT: LayoutSpec = LayoutSpec {
    id: "blend",
    name: "Blend",
    draw,
    aspects: &Aspect::ALL,
    artist_bg: false,
    artist_image: false,
    aligns_lyrics: true,
    lyrics_align: LyricsAlign::Right,
    flows_lyrics: true,
    writes_lyrics: false,
    shows_notes: false,
    animated_backdrop: false,
};

/// Shown while there is no art at all.
const BACKGROUND: Color32 = Color32::from_rgb(50, 50, 50);
/// Text on a light colour field.
const DARK_TEXT: Color32 = Color32::from_rgb(28, 28, 32);
/// Share of white's contrast that text tinted with the album colours keeps.
const TINT_KEEP: f32 = 0.9;
const TRACK_ALPHA: f32 = 0.2;
const ARTIST_ALPHA: f32 = 0.72;

/// Where the picture is gone, relative to its side, and the length over which it dissolves.
const DISSOLVE_END: f32 = 0.99;
const DISSOLVE_LENGTH: f32 = 0.49;
/// Part of the picture's side left to the text at the far end, at least; on a nearly square screen
/// the picture dissolves earlier to make room.
const TEXT_ROOM: f32 = 0.25;
/// Where the darkening of the field starts and is complete, relative to the end of the picture.
const DIM_START: f32 = -0.29;
const DIM_END: f32 = 0.26;
/// Strips the picture and the field are drawn in, enough for the curves to look smooth.
const STRIPS: usize = 96;

/// Smallest the title and artist shrink to fit, relative to their set sizes. Longer ones fade out at
/// the right margin as [`Heading`]s do.
const MIN_TITLE: f32 = 0.5;
const MIN_ARTIST: f32 = 0.6;
/// Largest the artist gets relative to a title that shrank to fit.
const ARTIST_TO_TITLE: f32 = 0.75;
/// Opacity of the shadow behind text on the picture, and its reach relative to the font size.
const SHADOW_ALPHA: f32 = 0.3;
const SHADOW_REACH: f32 = 0.16;

/// 0 below `from`, 1 above `to`, easing in between.
fn smoothstep(v: f32, from: f32, to: f32) -> f32 {
    ease((v - from) / (to - from))
}

/// Positions of the picture and the text.
#[derive(Clone, Copy, Debug)]
struct Frame {
    screen: Rect,
    /// The picture is on top and dissolves downwards, rather than on the left dissolving towards
    /// the right.
    vertical: bool,
    /// The whole picture: as tall as a wide screen or as wide as a tall one.
    picture: Rect,
    /// Where the picture has dissolved, relative to its side.
    end: f32,
    /// The shorter side of the screen.
    unit: f32,
    /// Right edge of the text.
    right: f32,
}

impl Frame {
    fn new(screen: Rect) -> Self {
        let (w, h) = (screen.width(), screen.height());
        let vertical = h >= w;
        let unit = w.min(h);
        let long = w.max(h) / unit.max(1.0);
        Self {
            screen,
            vertical,
            picture: Rect::from_min_size(screen.min, Vec2::splat(unit)),
            end: DISSOLVE_END.min(long - TEXT_ROOM),
            unit,
            right: screen.right() - w / 16.0,
        }
    }

    fn margin(&self) -> f32 {
        self.screen.width() / 16.0
    }

    /// Opacity of the picture `at` its side's length from the edge it starts at.
    fn opacity(&self, at: f32) -> f32 {
        1.0 - smoothstep(at, self.end - DISSOLVE_LENGTH, self.end)
    }

    /// Brightness of the field there, down to `dim` behind the text.
    fn field_brightness(&self, at: f32, dim: f32) -> f32 {
        let t = smoothstep(at, self.end + DIM_START, self.end + DIM_END);
        lerp(1.0, dim, t)
    }

    /// Position on the screen's long side, in picture sides from the edge it starts at.
    fn at(&self, pos: Pos2) -> f32 {
        let from_start = pos - self.screen.min;
        let along = if self.vertical {
            from_start.y
        } else {
            from_start.x
        };
        along / self.unit.max(1.0)
    }

    /// Widest the title and artist get: from where a picture on the left has faded from sight to
    /// the right margin, and from margin to margin below one on top.
    fn title_width(&self) -> f32 {
        if self.vertical {
            self.screen.width() - 2.0 * self.margin()
        } else {
            let gone = self.end - DISSOLVE_LENGTH * 0.1;
            self.right - (self.picture.left() + self.unit * gone)
        }
    }

    /// Horizontal extent of the lyrics: as wide as the Vibrant layout's beside the picture, and
    /// from margin to margin below it.
    fn lyrics_x_range(&self) -> egui::Rangef {
        let left = if self.vertical {
            self.screen.left() + self.margin()
        } else {
            let clear = self.picture.left() + self.unit * (self.end - DISSOLVE_LENGTH * 0.4);
            clear.max(self.right - vibrant::lyrics_width(self.screen.width()))
        };
        egui::Rangef::new(left.min(self.right), self.right)
    }

    /// Top of the lyrics' area: near the top of the screen, or where a picture on top is half gone.
    fn lyrics_top(&self) -> f32 {
        if self.vertical {
            self.screen.top() + self.unit * (self.end - DISSOLVE_LENGTH * 0.5)
        } else {
            self.screen.top() + self.unit * 0.06
        }
    }

    /// The progress line along the screen's bottom edge.
    fn progress_line(&self) -> Rect {
        let height = (self.unit * 0.004).max(2.0);
        Rect::from_min_max(
            Pos2::new(self.screen.left(), self.screen.bottom() - height),
            self.screen.right_bottom(),
        )
    }

    /// Strips along the long side covering `rect` with `texture`, which repeats every picture side
    /// from `uv` for the first, tinted by `tint` at each position.
    fn strips(
        &self,
        rect: Rect,
        texture: TextureId,
        uv: Rect,
        tint: impl Fn(f32) -> Color32,
    ) -> Shape {
        let mut mesh = Mesh::with_texture(texture);
        for i in 0..=STRIPS {
            let t = i as f32 / STRIPS as f32;
            let ends = if self.vertical {
                let y = lerp(rect.top(), rect.bottom(), t);
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)]
            } else {
                let x = lerp(rect.left(), rect.right(), t);
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())]
            };
            let color = tint(self.at(ends[0]));
            for pos in ends {
                let of = (pos - self.picture.min) / self.unit.max(1.0);
                mesh.vertices.push(Vertex {
                    pos,
                    uv: uv.min + of * uv.size(),
                    color,
                });
            }
            if i > 0 {
                let k = 2 * i as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        Shape::mesh(mesh)
    }

    /// Paints one song's field and the picture dissolving into it, at opacity `alpha`.
    fn paint_art(&self, painter: &Painter, art: &ArtTextures, alpha: f32) {
        let dim = art.field_tone.dim;
        painter.add(
            self.strips(self.screen, art.field.id(), super::FULL_UV, |at| {
                let v = (self.field_brightness(at, dim) * 255.0).round() as u8;
                with_alpha(Color32::from_gray(v), alpha)
            }),
        );
        let mut shown = self.picture;
        if self.vertical {
            shown.max.y = shown.min.y + self.unit * self.end;
        } else {
            shown.max.x = shown.min.x + self.unit * self.end;
        }
        painter.add(self.strips(
            shown,
            art.cover.id(),
            square_uv(art.cover.size_vec2()),
            |at| with_alpha(Color32::WHITE, self.opacity(at) * alpha),
        ));
    }
}

/// Text and bar colours over the field of `art`: white, or near black on a light field, with a hint
/// of the album colours when `tint` is on.
fn ink(art: Option<&ArtTextures>, tint: bool) -> Ink {
    let light = art.is_some_and(|a| a.field_tone.light);
    let scheme = art.map_or_else(Scheme::default, |a| a.scheme);
    let text = match (light, tint) {
        (false, false) => Color32::WHITE,
        (false, true) => {
            let brightness = luminance(Color32::from_gray(88));
            keep_white_contrast(scheme.text, brightness, TINT_KEEP)
        }
        (true, false) => DARK_TEXT,
        (true, true) => ensure_contrast(
            mix(DARK_TEXT, scheme.layer0, 0.75),
            Color32::from_gray(180),
            7.0,
        ),
    };
    Ink {
        text,
        soft: text,
        track: with_alpha(text, TRACK_ALPHA),
    }
}

/// The colours of `view`'s art, cross-fading with it from the previous song's.
fn view_ink(view: &View) -> Ink {
    let current = ink(view.art.current, view.tint);
    let Some(prev) = view.art.previous.filter(|_| view.art.fade < 1.0) else {
        return current;
    };
    let prev = ink(Some(prev), view.tint);
    let text = mix(current.text, prev.text, view.art.fade);
    Ink {
        text,
        soft: text,
        track: with_alpha(text, TRACK_ALPHA),
    }
}

/// Paints a title or artist with its right edge, or where it has faded out, at `right`.
fn paint_heading(
    painter: &Painter,
    frame: &Frame,
    heading: Heading,
    right: f32,
    top: f32,
    color: Color32,
) {
    let pos = Pos2::new(right - heading.shown_width(), top);
    if heading.is_cut() {
        heading.paint(painter, pos, 1.0);
    } else {
        paint_on_picture(painter, frame, pos, heading.galley, heading.size, color);
    }
}

/// The colour that sets text in `ink` off from the picture: dark behind light text, and light
/// behind dark text.
fn behind(ink: Color32) -> Color32 {
    if luminance(ink.to_opaque()) > 0.25 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Paints `galley` at `pos` in `color`. Where it reaches onto the picture a soft shadow, or
/// a glow behind dark text, sets it off, as strong as the picture is there.
fn paint_on_picture(
    painter: &Painter,
    frame: &Frame,
    pos: Pos2,
    galley: Arc<Galley>,
    font: f32,
    color: Color32,
) {
    let rect = galley.rect.translate(pos.to_vec2());
    let shade = SHADOW_ALPHA * frame.opacity(frame.at(rect.left_top()));
    let behind = behind(color);
    paint_text_halo(painter, pos, &galley, behind, shade, font * SHADOW_REACH);
    painter.galley_with_override_text_color(pos, galley, color);
}

/// The date above the time in `ink`: right-aligned like all text in the top-right corner,
/// clear of the picture, or in the top-left corner of a picture on top. Returns the area taken up.
fn paint_clock(painter: &Painter, frame: &Frame, view: &View, alpha: f32, ink: Color32) -> Rect {
    let (unit, size) = (frame.unit, view.sizes.clock);
    let date = painter.layout_no_wrap(
        view.now.format("%a %-d %b").to_string(),
        display_light(unit * 0.028 * size),
        Color32::WHITE,
    );
    let time = painter.layout_no_wrap(
        view.now.format("%H:%M").to_string(),
        display_bold(unit / 10.0 * size),
        Color32::WHITE,
    );
    let left = |galley: &Galley| {
        if frame.vertical {
            frame.screen.left() + frame.margin()
        } else {
            frame.right - galley.size().x
        }
    };
    let top = frame.screen.top() + unit * 0.045;
    let date_pos = Pos2::new(left(&date), top);
    let time_pos = Pos2::new(left(&time), top + date.size().y - unit * 0.005 * size);
    let area = date
        .rect
        .translate(date_pos.to_vec2())
        .union(time.rect.translate(time_pos.to_vec2()));
    if alpha > 0.0 {
        for (pos, galley, a) in [(date_pos, date, 0.75), (time_pos, time, 0.9)] {
            if frame.vertical {
                let shade = SHADOW_ALPHA * alpha;
                paint_text_halo(painter, pos, &galley, behind(ink), shade, unit * 0.012);
            }
            painter.galley_with_override_text_color(pos, galley, with_alpha(ink, a * alpha));
        }
    }
    area
}

/// Height of the active lyric line's top in an area from `top` to `bottom` with lines of font size
/// `base`, leaving room for the line above it when the flow shows one.
fn lyrics_slot(top: f32, bottom: f32, base: f32, line_above: bool) -> f32 {
    let above = base * if line_above { 2.0 } else { 0.8 };
    let spare = (bottom - top - base * 7.0) * 0.6;
    (top + above.max(spare)).min(bottom.max(top))
}

/// Draws the layout and returns the command a click asked for, if any. Clicks away from the
/// progress line toggle play/pause.
pub fn draw(ui: &mut egui::Ui, view: &View) -> Option<Command> {
    let screen = ui.max_rect();
    let painter = ui.painter_at(screen);
    let id = Id::unique("blend-layout");
    let background = (!view.capture).then(|| ui.interact(screen, id, Sense::click()));
    let command = paint(ui, &painter, &Frame::new(screen), view, id);
    command.or_else(|| {
        background
            .filter(|r| r.clicked())
            .map(|_| Command::TogglePause)
    })
}

fn paint(ui: &egui::Ui, painter: &Painter, frame: &Frame, view: &View, id: Id) -> Option<Command> {
    let Frame { screen, unit, .. } = *frame;
    let ink = view_ink(view);

    painter.rect_filled(screen, 0.0, BACKGROUND);
    if let Some(prev) = view.art.previous.filter(|_| view.art.fade < 1.0) {
        frame.paint_art(painter, prev, 1.0);
    }
    if let Some(cur) = view.art.current {
        frame.paint_art(painter, cur, view.art.fade);
    }
    // The field is all soft gradient, on the live display as in exports.
    paint_grain(painter, screen);

    let command = paint_progress(ui, painter, frame, view, &ink, id);

    let show_clock = view.show_clock && !view.capture;
    let clock_t = ease(
        ui.ctx()
            .animate_bool_with_time(id.with("clock"), show_clock, 0.4),
    );
    let clock = paint_clock(painter, frame, view, clock_t, ink.text);
    let up_next = UpNext::new(ui, screen, view)
        .aligned_to(frame.right)
        .clear_of(clock, unit * 0.03, clock_t);
    // Over a picture on top, light text gets a dark halo.
    let halo = if frame.vertical && behind(ink.text) == Color32::BLACK {
        0.4
    } else {
        0.0
    };
    let colors = up_next::Colors::from_ink(&ink, ARTIST_ALPHA, halo);
    up_next.paint(painter, view, &colors);

    // Title and artist, up from the bottom.
    let (title, artist) = match &view.player.current {
        Some(song) => (song.title.as_str(), song.artist.as_str()),
        None if view.player.connected => ("Nothing playing", ""),
        None => (view.player.waiting_text(), ""),
    };
    let width = frame.title_width();
    let title_size = unit / 9.0 * 0.9 * view.sizes.title;
    let artist_size = unit / 9.0 * 0.45 * view.sizes.artist;
    let min = title_size * MIN_TITLE;
    let title = Heading::new(
        painter,
        title,
        display_bold,
        [title_size, min],
        width,
        ink.text,
    );
    // The artist stays the smaller of the two next to a shrunken title, unless the sizes set for
    // them say otherwise.
    let ratio = (artist_size / title_size).max(ARTIST_TO_TITLE);
    let min = artist_size * MIN_ARTIST;
    let artist_size = artist_size.min(title.size * ratio);
    let artist_color = with_alpha(ink.text, ARTIST_ALPHA);
    let artist = Heading::new(
        painter,
        artist,
        display_bold,
        [artist_size, min],
        width,
        artist_color,
    );
    let artist_top = screen.bottom() - unit * 0.055 - artist.galley.size().y;
    let title_top = artist_top + unit * 0.006 - title.galley.size().y;
    paint_heading(painter, frame, title, frame.right, title_top, ink.text);
    paint_heading(
        painter,
        frame,
        artist,
        frame.right,
        artist_top,
        artist_color,
    );

    // Lyrics between the top, or a picture on top, and the title.
    let x_range = frame.lyrics_x_range();
    let bottom = title_top - unit * 0.03;
    let top = frame.lyrics_top();
    if bottom > top && x_range.span() > 0.0 {
        let base = (screen.height() / 22.0).min(x_range.span() / 14.0) * view.sizes.lyrics;
        let synced =
            matches!(&view.lyrics, LyricsState::Found(l) if matches!(**l, Lyrics::Synced(_)));
        let line_above = !(synced && view.lyrics_flow == LyricsFlow::Stacked);
        // Beside the picture the clock and the card are above the lyrics.
        let below_clock = if frame.vertical {
            top
        } else {
            lerp(top, clock.bottom().max(top), clock_t)
        };
        let clear = up_next.clear_below(below_clock, unit * 0.02).min(bottom);
        // Lines dissolve over their own height at the area's edge; the active one stays whole.
        let slot = lyrics_slot(top, bottom, base, line_above).max((clear + base).min(bottom));
        let area = Rect::from_x_y_ranges(x_range, clear..=bottom);
        paint_lyrics(ui, painter, area, slot, base, view, ink.text);
    }
    command
}

/// The thin progress line along the bottom edge, which seeks on click or drag unless capturing.
fn paint_progress(
    ui: &egui::Ui,
    painter: &Painter,
    frame: &Frame,
    view: &View,
    ink: &Ink,
    id: Id,
) -> Option<Command> {
    let song = view.player.current.as_ref()?;
    let duration = song.duration.unwrap_or_default();
    let progress = view.player.progress();
    let track = frame.progress_line();
    if view.capture {
        paint_seek_bar(painter, track, progress, 0.0, ink);
        return None;
    }
    let pad = Vec2::new(0.0, frame.unit * 0.02);
    let bar = seek_input(
        ui,
        id.with("seek"),
        track,
        pad,
        progress,
        !duration.is_zero(),
    );
    // Grows upwards from the edge under the pointer.
    let mut grown = track;
    grown.min.y -= track.height() * bar.hover;
    paint_seek_bar(painter, grown, bar.shown, 0.0, ink);
    bar.seek
        .map(|fraction| Command::SeekTo(duration.mul_f32(fraction)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: f32, h: f32) -> Frame {
        Frame::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)))
    }

    #[test]
    fn picture_fills_the_shorter_side() {
        let wide = frame(1920.0, 1080.0);
        assert!(!wide.vertical);
        assert_eq!(wide.picture.size(), Vec2::splat(1080.0));
        assert!(frame(1080.0, 1920.0).vertical && frame(1080.0, 1080.0).vertical);
    }

    #[test]
    fn picture_dissolves_before_its_edge() {
        for (w, h) in [
            (1920.0, 1080.0),
            (3440.0, 1440.0),
            (1100.0, 1080.0),
            (1080.0, 1920.0),
            (1080.0, 1080.0),
        ] {
            let f = frame(w, h);
            assert_eq!(f.opacity(0.0), 1.0, "{w}x{h}");
            assert_eq!(f.opacity(f.end), 0.0);
            assert!(f.end <= DISSOLVE_END && f.end >= 0.7);
            let steps: Vec<f32> = (0..=100).map(|i| f.opacity(i as f32 / 100.0)).collect();
            assert!(steps.windows(2).all(|s| s[1] <= s[0]));
            // The field is darkest behind the text and untouched where the picture is whole.
            assert_eq!(f.field_brightness(0.0, 0.5), 1.0);
            assert!((f.field_brightness(2.0, 0.5) - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn text_stays_clear_of_the_picture() {
        let f = frame(1920.0, 1080.0);
        assert_eq!(f.right, 1800.0);
        assert_eq!(frame(1080.0, 1920.0).title_width(), 945.0);
        for (w, h) in [(3440.0, 1440.0), (1840.0, 1000.0), (1300.0, 1080.0)] {
            let f = frame(w, h);
            let left = Pos2::new(f.right - f.title_width(), h);
            assert!(f.opacity(f.at(left)) < 0.03, "{w}x{h}");
            assert!(f.title_width() > w * 0.15, "{w}x{h}");
        }
        for (w, h) in [(1920.0, 1080.0), (1300.0, 1080.0), (1080.0, 1080.0)] {
            let f = frame(w, h);
            let x = f.lyrics_x_range();
            assert_eq!(x.max, f.right);
            assert!(x.span() > w * 0.3, "{w}x{h}: {x:?}");
            assert!(f.lyrics_top() < h * 0.6);
        }
    }

    #[test]
    fn active_line_leaves_room_around_it() {
        // Plenty of room: the lines sit towards the middle.
        assert!(lyrics_slot(60.0, 800.0, 50.0, false) > 200.0);
        // Little room: the active line stays near the top, below the previous one if it shows.
        assert_eq!(lyrics_slot(500.0, 800.0, 50.0, false), 540.0);
        assert_eq!(lyrics_slot(500.0, 800.0, 50.0, true), 600.0);
        assert_eq!(lyrics_slot(500.0, 520.0, 50.0, true), 520.0);
    }

    #[test]
    fn text_is_dark_only_on_a_light_field() {
        assert_eq!(ink(None, false).text, Color32::WHITE);
        assert!(luminance(ink(None, true).text) > 0.7);
        let ctx = egui::Context::default();
        let cover = |v: u8| {
            let image = image::RgbaImage::from_pixel(8, 8, [v, v, v, 255].into());
            crate::art::upload(&ctx, "a", crate::art::cover_images(image.into(), None))
        };
        for tint in [false, true] {
            assert!(luminance(ink(Some(&cover(240)), tint).text) < 0.1);
            assert!(luminance(ink(Some(&cover(100)), tint).text) > 0.7);
        }
        assert_eq!(behind(DARK_TEXT), Color32::WHITE);
        assert_eq!(behind(Color32::WHITE), Color32::BLACK);
    }
}
