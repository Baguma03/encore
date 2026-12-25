//! Layout that looks like a page of handwriting: one muted colour from the cover with a trace of
//! paper grain, a small cover with the title and artist at the top, and the lyrics below it in
//! Caveat, written out letter by letter. The pen works one line ahead: the line being sung stays
//! in one place, larger and brightest, with the one before it above and the next one written
//! below it, and the three move up a line at a time. Alternatively each line is written as it is
//! sung, and a full page clears for the next. What shows depends only on the playback position,
//! so a pause stops the pen, a seek lands on the lines as written by then, and exported clips
//! match the display. The page is signed by whoever sings the line, or by the song's artist when
//! that is not known. A small drawing passes the time before the first line of synced lyrics where
//! that is long enough. In wide windows everything below the title and artist keeps to the left half,
//! and notes about the song are printed on the right one, where small drawings take turns on the
//! display when Genius has nothing about it.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use egui::emath::TSTransform;
use egui::epaint::text::{Glyph, PlacedRow};
use egui::epaint::{Galley, Mesh, TextShape, Vertex};
use egui::{
    Color32, ColorImage, FontFamily, FontId, Id, Painter, Pos2, Rect, Sense, TextureHandle,
    TextureOptions, Vec2,
};
use encore::genius::Page;
use encore::lyrics::{singers, Lyrics, LyricsState, Singers};

use super::backdrop::grain;
use super::classic;
use super::doodles::Place;
use super::flowing_lyrics::{trio_scale, SIDE_SCALE, STACK_SCROLL};
use super::fonts::HANDWRITING;
use super::scheme::{contrast, from_hsl, mix, to_hsl, Ink};
use super::up_next::{self, UpNext};
use super::widgets::{ease, lerp, Heading};
use super::{display_bold, display_light, doodles, fit_text, notes, toasts, with_alpha, View};
use crate::art::ArtTextures;
use crate::config::{LyricsAlign, LyricsWriting};
use crate::export::Aspect;
use crate::layout::LayoutSpec;
use crate::player::{Command, PlayState, SongInfo};

pub static LAYOUT: LayoutSpec = LayoutSpec {
    id: "handwritten",
    name: "Handwritten",
    draw,
    aspects: &Aspect::ALL,
    artist_bg: false,
    artist_image: false,
    aligns_lyrics: false,
    lyrics_align: LyricsAlign::Left,
    flows_lyrics: false,
    writes_lyrics: true,
    shows_notes: true,
    animated_backdrop: false,
};

/// Colour of the writing.
pub(super) const INK: Color32 = Color32::from_rgb(0xf8, 0xf3, 0xe9);
/// Page colour without album colours or art.
const PLAIN_PAPER: Color32 = Color32::from_rgb(0x5b, 0x54, 0x4b);
/// Contrast the ink keeps against the page, which leaves the fainter lines readable.
const INK_CONTRAST: f32 = 6.0;
/// HSL lightness range and highest saturation of the page.
const PAPER_LIGHTNESS: [f32; 2] = [0.25, 0.37];
const PAPER_SATURATION: f32 = 0.4;

/// Title and artist sizes beside the cover, relative to the window's shorter side.
const TITLE_SIZE: f32 = 0.036;
const ARTIST_SIZE: f32 = 0.029;
/// The name signed under the lyrics, relative to the window's shorter side, and the largest it
/// gets.
const SIGNATURE_SIZE: f32 = 0.05;
const MAX_SIGNATURE: f32 = 0.08;
/// Where the performer changes: the longest times in seconds for the old name to fade out before
/// the line and for the new one to be written from there on, and the largest shares of the time
/// between two changes these take, which leave each name whole for a moment.
const SIGNATURE_LEAVES: f64 = 0.5;
const SIGNATURE_WRITING: f64 = 2.5;
const SIGNATURE_LEAVES_SHARE: f64 = 0.3;
const SIGNATURE_WRITING_SHARE: f64 = 0.6;
/// Longest time in seconds for one name to fade into the next without motion.
const SIGNATURE_FADE: f64 = 0.35;
/// The date and time, relative to the window's shorter side.
const CLOCK_SIZE: f32 = 0.024;
/// Smallest a long title, artist or signature shrinks, relative to its set size.
const MIN_HEADING: f32 = 0.75;
/// Distance from the header to the page.
const PAGE_GAP: f32 = 0.07;
/// Distance the page keeps from the Up next card.
const CARD_GAP: f32 = 0.035;
/// Distance from the cover to the title and artist.
const HEADER_GAP: f32 = 0.025;

/// Largest lyrics, relative to the window's shorter side, at the default size setting.
const LYRICS_SIZE: f32 = 0.079;
/// Right edge of the page under the header in wide windows, relative to the window.
const LEFT_HALF: f32 = 0.48;
/// Left edge of the notes, relative to the window, and the widest they get, relative to its shorter
/// side, which keeps their lines easy to read.
const NOTES_LEFT: f32 = 0.555;
const NOTES_WIDTH: f32 = 0.8;
/// Smallest title on the page of a song without lyrics before it wraps, relative to the
/// window's shorter side.
const MIN_TITLE: f32 = 0.055;

/// Room above the line being sung when the pen works ahead, relative to the largest lyrics, and
/// the most of the page's height it takes.
const ABOVE: f32 = 2.5;
const ABOVE_SHARE: f32 = 0.36;
/// Largest share of a line's time the lines take to move up, and the share of that after which
/// the pen starts on the next one.
const GLIDE_SHARE: f64 = 0.45;
const PEN_WAIT: f64 = 0.4;
/// Height over which lines dissolve above the page's top edge and at its bottom one, relative to
/// the font size, and the most of the space under the header it takes.
const TOP_EDGE: f32 = 0.6;
const EDGE: f32 = 0.2;
const TOP_EDGE_SHARE: f32 = 0.8;

/// The highlighter: seconds a stroke as wide as the page takes, the shortest stroke, the lift
/// between two rows, and the largest share of a line's time until it is done.
const MARK_TIME: f64 = 0.55;
const MIN_MARK: f64 = 0.16;
const MARK_LIFT: f64 = 0.05;
const MARK_SHARE: f64 = 0.4;
/// Reach of a stroke above and below the baseline and past the text, relative to the font size.
const MARK_ABOVE: f32 = 0.67;
const MARK_BELOW: f32 = 0.18;
const MARK_REACH: f32 = 0.14;
/// Opacity of a stroke, and of its denser ends.
const MARK_ALPHA: f32 = 0.88;
const MARK_DENSE: f32 = 0.98;
/// Writing on a stroke.
const MARKED_INK: Color32 = Color32::from_rgb(0x24, 0x20, 0x1c);
/// HSL of the stroke without album colours or for a grey cover, and the lightness and range of
/// saturation of others.
const PLAIN_MARK: [f32; 3] = [70.0, 0.55, 0.74];
const MARK_LIGHTNESS: f32 = 0.74;
const MARK_SATURATION: [f32; 2] = [0.42, 0.68];

/// Most steps on a page: lines, or groups of lines sung together.
const PAGE_STEPS: usize = 4;
/// Distance between the rows of a wrapped line, and the space between lines on top of that,
/// relative to the font size.
const ROW_PITCH: f32 = 0.98;
const LINE_GAP: f32 = 0.46;
/// Smallest writing relative to the largest, before pages are broken up instead.
const MIN_SIZE: f32 = 0.62;
/// Font size words are measured at.
const MEASURE_SIZE: f32 = 64.0;

/// Letters written a second when there is no hurry.
const PEN_SPEED: f64 = 11.0;
/// Largest share of a line's time spent writing the next one.
const WRITING_SHARE: f64 = 0.7;
/// For lines written as they are sung: the seconds they start early, the shortest time to write
/// one, and the share of its time that may take.
const LIVE_LEAD: f64 = 0.15;
const MIN_WRITING: f64 = 0.3;
const MAX_LIVE_SHARE: f64 = 0.78;
/// Seconds the first line is finished ahead of its time, and a line after a gap or a line held
/// for more than [`LONG_LINE`] seconds, which would otherwise wait for long.
const FIRST_AHEAD: f64 = 1.0;
const GAP_AHEAD: f64 = 1.75;
const LONG_LINE: f64 = 8.0;
/// Longest time in seconds lines take to clear off the page, and the most of a line's time.
const CLEAR: f64 = 0.25;
const CLEAR_SHARE: f64 = 0.2;
/// Longest time in seconds for a line to fade once sung.
const FADE: f64 = 0.35;
/// Seconds for a line to appear without motion.
const STILL_FADE: f64 = 0.25;
/// Opacity of the lines still to come and of those already sung.
const UPCOMING_ALPHA: f32 = 0.66;
const SUNG_ALPHA: f32 = 0.36;
/// Seconds between the title and the artist being written.
const TITLE_REST: f64 = 0.3;

/// Width of the soft edge at the pen, how far letters may reach past their own space, and the
/// lean of the edge, which follows the script's. The first two are relative to the font size.
const PEN_SOFTNESS: f32 = 0.4;
const OVERHANG: f32 = 0.3;
const SLANT: f32 = 0.2;

/// Seconds for the title to move between the header and the page.
const TITLE_MOVE: f32 = 0.35;
/// Opacity of the artist, the date and the time.
const QUIET_ALPHA: f32 = 0.75;

fn handwriting(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(HANDWRITING.into()))
}

/// Whether a window of this size has a right half beside the lyrics, for the notes.
pub fn is_wide(size: Vec2) -> bool {
    size.x > size.y * 1.2
}

/// What was clicked.
#[derive(Debug, PartialEq)]
enum Click<'a> {
    /// The page, anywhere but on the credit.
    Page,
    /// The credit of the notes, with the address it stands for.
    Credit(&'a str),
}

/// Draws the layout and returns the command a click asked for, if any. A click on the credit of
/// the notes opens the song's page on genius.com in the browser instead.
pub fn draw(ui: &mut egui::Ui, view: &View) -> Option<Command> {
    match draw_page(ui, view)? {
        Click::Page => Some(Command::TogglePause),
        Click::Credit(url) => {
            toasts::open_on_desktop(url);
            None
        }
    }
}

/// Draws the layout and tells what was clicked, if anything.
fn draw_page<'a>(ui: &mut egui::Ui, view: &View<'a>) -> Option<Click<'a>> {
    let screen = ui.max_rect();
    let id = Id::unique("handwritten-layout");
    let background = (!view.capture).then(|| ui.interact(screen, id, Sense::click()));
    let background_click = || {
        background
            .as_ref()
            .is_some_and(|r| r.clicked())
            .then_some(Click::Page)
    };
    let painter = ui.painter_at(screen);
    let unit = screen.width().min(screen.height());

    painter.rect_filled(screen, 0.0, page_colour(view));
    paint_paper_grain(&painter, screen);

    let ink = Ink {
        text: INK,
        soft: INK,
        track: with_alpha(INK, 0.16),
    };
    let up_next = UpNext::new(ui, screen, view);
    let sheet = Sheet::new(&painter, screen, &up_next, view);

    let show_clock = view.show_clock && !view.capture;
    let clock_t = ease(
        ui.ctx()
            .animate_bool_with_time(id.with("clock"), show_clock, 0.4),
    );
    paint_clock(&painter, &sheet, unit, view, clock_t);

    let Some(song) = view.player.current.as_ref() else {
        let text = if view.player.connected {
            "Nothing playing"
        } else {
            view.player.waiting_text()
        };
        let size = unit * LYRICS_SIZE;
        let width = sheet.page.width();
        let galley = fit_text(&painter, text, handwriting, size, width, INK);
        let pos = Pos2::new(
            sheet.page.left(),
            sheet.page.center().y - galley.size().y / 2.0,
        );
        painter.galley(pos, galley, INK);
        return background_click();
    };

    // Without lyrics the title moves from beside the cover onto the page.
    let written = ease(ui.ctx().animate_bool_with_time(
        id.with("title-page"),
        !has_lyrics(view),
        TITLE_MOVE,
    ));
    paint_header(&painter, &sheet, unit, view, 1.0 - written);
    if written > 0.0 {
        paint_title_page(&painter, &sheet, unit, view, song, written);
    }
    let mut on_page = OnPage::default();
    if written < 1.0 {
        on_page = paint_lyrics(&painter, &sheet, unit, view, song, 1.0 - written);
        if let LyricsState::Found(lyrics) = &view.lyrics {
            sign(&painter, &sheet, view, lyrics, &song.artist, 1.0 - written);
        }
    }
    let has_notes = is_wide(screen.size()) && view.player.state != PlayState::Stopped;
    let notes_area = notes_area(screen, &sheet, &up_next, view);
    let first = on_page.first.filter(|_| has_lyrics(view));
    let is_bare =
        has_notes && !view.capture && view.notes_missing && view.notes.is_none_or(Page::is_empty);
    let plan = doodles::Plan::new(song, first, is_bare, view.motion);
    let now = view.player.elapsed().as_secs_f64();
    let drawing = doodles::showing(ui.ctx(), id.with("drawings"), song, plan, now);
    if let Some((stay, shown)) = drawing {
        let paint = |area, alpha| doodles::paint(&painter, area, unit, view, stay, alpha);
        match stay.place {
            Place::Lyrics => paint(sheet.page, shown * (1.0 - written)),
            Place::Notes if has_notes => paint(notes_area, shown),
            Place::Notes => {}
        }
    }
    up_next.paint(
        &painter,
        view,
        &up_next::Colors::from_ink(&ink, QUIET_ALPHA, 0.0),
    );

    // Notes wait until a drawing in their place has gone.
    let is_free = drawing.is_none_or(|(stay, _)| stay.place != Place::Notes);
    let page = view.notes.filter(|_| has_notes && is_free);
    let arrived = notes_arrived(ui.ctx(), id.with("notes"), page);
    let credit =
        page.and_then(|_| notes::paint(ui, notes_area, on_page.level, unit, view, arrived));

    credit.map(Click::Credit).or_else(background_click)
}

/// How far the notes have faded in, from 0 to 1, since `page` took the place of another one or
/// of none.
fn notes_arrived(ctx: &egui::Context, id: Id, page: Option<&Page>) -> f32 {
    let page = page.map(|p| p.id);
    let before = ctx.data_mut(|d| {
        let before = d.get_temp::<Option<u64>>(id);
        d.insert_temp(id, page);
        before
    });
    let stays = page.is_some() && before.is_none_or(|b| b == page);
    let seconds = if stays { notes::FADE_IN as f32 } else { 0.0 };
    let arrived = ctx.animate_bool_with_time(id, stays, seconds);
    if page.is_some() && !stays {
        ctx.request_repaint();
    }
    ease(arrived)
}

/// Where the notes go: beside the lyrics, between the Up next card and the clock, whether or not
/// these show.
fn notes_area(screen: Rect, sheet: &Sheet, up_next: &UpNext, view: &View) -> Rect {
    let unit = screen.width().min(screen.height());
    let left = screen.left() + screen.width() * NOTES_LEFT;
    let right = sheet.right.min(left + unit * NOTES_WIDTH);
    let top = sheet
        .page
        .top()
        .max(up_next.rect().bottom() + unit * CARD_GAP);
    let bottom = sheet.footer - unit * CLOCK_SIZE * view.sizes.clock * 1.6;
    Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom))
}

/// Whether the page shows lyrics, or is waiting for them, rather than the title.
fn has_lyrics(view: &View) -> bool {
    view.lyrics_enabled
        && match &view.lyrics {
            LyricsState::Loading => true,
            LyricsState::NotFound => false,
            LyricsState::Found(lyrics) => match lyrics.as_ref() {
                Lyrics::Synced(lines) => lines.iter().any(|l| !l.text.trim().is_empty()),
                Lyrics::Plain(lines) => lines.iter().any(|l| !l.trim().is_empty()),
            },
        }
}

/// Where the parts of the page go.
struct Sheet {
    /// Right edge of the clock.
    right: f32,
    cover: Rect,
    /// The title and artist beside the cover.
    header: Option<[Heading; 2]>,
    /// The page under the header, where the lyrics are written.
    page: Rect,
    /// Baseline of the signature under the page, and its font size.
    signature: f32,
    signature_size: f32,
    /// Baseline of the clock, and its largest width.
    footer: f32,
    clock_width: f32,
}

impl Sheet {
    /// In wide windows everything under the header but the clock keeps to the left half, and the
    /// title and artist may run up to the Up next card's place, whether or not it shows. In tall
    /// and square ones, or with a card enlarged into the left half, the header has the full width
    /// and moves down below the card while it shows. The lyrics keep clear of the card and the
    /// header's lower place throughout, so the writing holds still.
    fn new(painter: &Painter, screen: Rect, up_next: &UpNext, view: &View) -> Self {
        let (w, h) = (screen.width(), screen.height());
        let unit = w.min(h);
        let wide = is_wide(screen.size());
        let side = if wide { w * 0.065 } else { w * 0.08 };
        let left = screen.left() + side;
        let right = screen.right() - side;
        let page_right = if wide {
            screen.left() + w * LEFT_HALF
        } else {
            right
        };
        let cover = unit * if wide { 0.125 } else { 0.14 };
        let top = screen.top() + if wide { h * 0.07 } else { unit * 0.075 };
        let card = up_next.rect();
        let gap = unit * CARD_GAP;
        let (header_top, header_right, lowest) = if wide && card.left() - gap >= page_right {
            (top, card.left() - gap, top)
        } else {
            let lowest = top.max(card.bottom() + gap);
            (up_next.clear_below(top, gap), right, lowest)
        };
        let cover = Rect::from_min_size(Pos2::new(left, header_top), Vec2::splat(cover));

        let width = header_right - cover.right() - unit * HEADER_GAP;
        let header = view.player.current.as_ref().map(|song| {
            let fit = |text: &str, font: fn(f32) -> FontId, size: f32| {
                let sizes = [size, size * MIN_HEADING];
                Heading::new(painter, text, font, sizes, width, INK)
            };
            let title_size = unit * TITLE_SIZE * view.sizes.title;
            let title = fit(&song.title, display_bold, title_size);
            // The artist shrinks along with a long title, to stay the smaller of the two.
            let artist_size = unit * ARTIST_SIZE * view.sizes.artist * title.size / title_size;
            [title, fit(&song.artist, display_light, artist_size)]
        });
        let text: f32 = header.iter().flatten().map(|h| h.galley.size().y).sum();
        let page_top = lowest + cover.height().max(text + unit * 0.004) + unit * PAGE_GAP;
        // As far from the bottom edge as the cover is from the top one.
        let footer = screen.bottom() - (top - screen.top());
        let signature_size = unit * (SIGNATURE_SIZE * view.sizes.artist).min(MAX_SIGNATURE);
        // On the clock's line in wide windows, which have the clock on the other side, and above
        // it in others.
        let signature = if wide {
            footer
        } else {
            footer - unit * (0.02 + CLOCK_SIZE * view.sizes.clock) - signature_size * 0.3
        };
        let bottom = signature - signature_size * 1.1;
        Self {
            right,
            cover,
            header,
            page: Rect::from_min_max(Pos2::new(left, page_top), Pos2::new(page_right, bottom)),
            signature,
            signature_size,
            footer,
            clock_width: right - if wide { page_right + gap } else { left },
        }
    }
}

/// The page's colour: the cover's, or plain paper with album colours off, cross-fading between
/// songs.
pub(super) fn page_colour(view: &View) -> Color32 {
    let of = |art: Option<&ArtTextures>| match art.filter(|_| view.tint) {
        Some(art) => paper(art.dominant, most_vivid(&art.palette)),
        None => PLAIN_PAPER,
    };
    let current = of(view.art.current);
    match view.art.previous.filter(|_| view.art.fade < 1.0) {
        Some(previous) => mix(current, of(Some(previous)), view.art.fade),
        None => current,
    }
}

/// The palette's most colourful entry, with some preference for the more prominent ones, which
/// come first.
fn most_vivid(palette: &[Color32]) -> Option<Color32> {
    let score = |i: usize, c: Color32| {
        let [_, s, l] = to_hsl(c);
        s * (1.0 - (2.0 * l - 1.0).abs()) / (1.0 + 0.25 * i as f32)
    };
    let scored = palette.iter().enumerate().map(|(i, c)| (score(i, *c), *c));
    scored.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, c)| c)
}

/// A muted shade for the page, dark enough for the ink: the hue of the cover's most vivid
/// colour, at a strength and lightness halfway between it and the cover's average. Mixing the
/// two as colours could give a hue the cover doesn't have.
fn paper(average: Color32, vivid: Option<Color32>) -> Color32 {
    let [_, average_s, average_l] = to_hsl(average);
    let [h, vivid_s, vivid_l] = to_hsl(vivid.unwrap_or(average));
    let (s, l) = ((average_s + vivid_s) / 2.0, (average_l + vivid_l) / 2.0);
    let [low, high] = PAPER_LIGHTNESS;
    let paper = from_hsl([h, s.min(PAPER_SATURATION), l.clamp(low, high)]);
    (0..=20)
        .map(|step| mix(Color32::BLACK, paper, step as f32 / 20.0))
        .find(|c| contrast(INK, *c) >= INK_CONTRAST)
        .unwrap_or(Color32::BLACK)
}

/// The highlighter's colour, cross-fading between songs like the page.
pub(super) fn mark_colour(view: &View) -> Color32 {
    let of = |art: Option<&ArtTextures>| marker(art.filter(|_| view.tint).map(|a| &a.palette[..]));
    let current = of(view.art.current);
    match view.art.previous.filter(|_| view.art.fade < 1.0) {
        Some(previous) => mix(current, of(Some(previous)), view.art.fade),
        None => current,
    }
}

/// A soft marker shade: a second hue of the cover's when it has one that differs clearly from
/// the page's, else the page's own, much lighter than the page.
fn marker(palette: Option<&[Color32]>) -> Color32 {
    let vivid = palette.and_then(most_vivid).map(to_hsl);
    let Some([hue, saturation, _]) = vivid.filter(|[_, s, _]| *s >= 0.15) else {
        return from_hsl(PLAIN_MARK);
    };
    let apart = |h: f32| {
        let d = (h - hue).rem_euclid(360.0);
        d.min(360.0 - d)
    };
    let second = palette.unwrap_or_default().iter().map(|c| to_hsl(*c));
    let second = second
        .filter(|[h, s, l]| apart(*h) >= 40.0 && *s >= 0.3 && (0.2..0.9).contains(l))
        .max_by(|a, b| a[1].total_cmp(&b[1]));
    let [hue, saturation, _] = second.unwrap_or([hue, saturation, 0.0]);
    let [low, high] = MARK_SATURATION;
    from_hsl([hue, saturation.clamp(low, high), MARK_LIGHTNESS])
}

/// Side of the tiled paper texture in pixels.
const PAPER_TILE: usize = 256;

/// Lightness of the paper texture at a texel, in 8-bit levels around zero: fine grain over
/// broad, soft unevenness.
fn paper_texel(x: usize, y: usize) -> i32 {
    const CELL: usize = 8;
    let coarse = |cx: usize, cy: usize| {
        let cells = PAPER_TILE / CELL;
        f32::from(grain(
            (cx % cells) as u32 + 7919,
            (cy % cells) as u32 + 104_729,
        )) - 1.0
    };
    let (cx, cy) = (x / CELL, y / CELL);
    let (tx, ty) = (
        (x % CELL) as f32 / CELL as f32,
        (y % CELL) as f32 / CELL as f32,
    );
    let row = |cy| coarse(cx, cy) * (1.0 - tx) + coarse(cx + 1, cy) * tx;
    let soft = row(cy) * (1.0 - ty) + row(cy + 1) * ty;
    let fine = f32::from(grain(x as u32, y as u32)) - 1.0;
    (fine * 2.0 + soft).round() as i32
}

fn paint_paper_grain(painter: &Painter, rect: Rect) {
    let ctx = painter.ctx();
    let id = Id::unique("handwritten-paper");
    let texture = ctx
        .data_mut(|d| d.get_temp::<TextureHandle>(id))
        .unwrap_or_else(|| {
            let pixels = (0..PAPER_TILE * PAPER_TILE)
                .map(|i| {
                    let v = paper_texel(i % PAPER_TILE, i / PAPER_TILE);
                    let level = v.unsigned_abs() as u8;
                    if v > 0 {
                        // Zero alpha in premultiplied colour blends additively.
                        Color32::from_rgba_premultiplied(level, level, level, 0)
                    } else {
                        Color32::from_black_alpha(level * 2)
                    }
                })
                .collect();
            let image = ColorImage::new([PAPER_TILE; 2], pixels);
            let options = TextureOptions::NEAREST_REPEAT;
            let texture = ctx.load_texture("handwritten-paper", image, options);
            ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    // One texel per physical pixel.
    let scale = ctx.pixels_per_point() / PAPER_TILE as f32;
    let uv = Rect::from_min_max(
        (rect.min.to_vec2() * scale).to_pos2(),
        (rect.max.to_vec2() * scale).to_pos2(),
    );
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

/// The cover with the title and artist beside it, the text at opacity `alpha`.
fn paint_header(painter: &Painter, sheet: &Sheet, unit: f32, view: &View, alpha: f32) {
    classic::paint_art(painter, sheet.cover, view, 0.08);
    let Some([title, artist]) = sheet.header.as_ref().filter(|_| alpha > 0.0) else {
        return;
    };
    let x = sheet.cover.right() + unit * HEADER_GAP;
    let gap = unit * 0.004;
    // Large text runs past the cover downwards only.
    let height = title.galley.size().y + gap + artist.galley.size().y;
    let top = (sheet.cover.center().y - height / 2.0).max(sheet.cover.top());
    let artist_top = top + title.galley.size().y + gap;
    title.paint(painter, Pos2::new(x, top), alpha);
    artist.paint(painter, Pos2::new(x, artist_top), alpha * QUIET_ALPHA);
}

/// Distance from a galley's top to the baseline of its first row.
pub(super) fn baseline(galley: &Galley) -> f32 {
    let row = galley.rows.first();
    let glyph = row.and_then(|r| Some((r, r.glyphs.first()?)));
    glyph.map_or(galley.size().y, |(r, g)| r.pos.y + g.pos.y)
}

/// Who signs the page from when on, in seconds into the song. Neighbours have different names, and
/// the first one signs from the start.
struct Signatures(Vec<(f64, String)>);

/// A name's turn to sign the page, in seconds into the song.
#[derive(Debug, PartialEq)]
struct Turn<'a> {
    name: &'a str,
    from: f64,
    until: f64,
    /// The name before it.
    before: Option<&'a str>,
}

impl Signatures {
    /// The performers of the lines, and `artist` before the first line and where a line has
    /// none. Of lines that start together the last one counts.
    fn new(singers: &Singers, lyrics: &Lyrics, artist: &str) -> Self {
        let mut names = vec![(f64::NEG_INFINITY, artist)];
        for (line, (time, _)) in singers::sung(lyrics).into_iter().enumerate() {
            let Some(time) = time.map(|t| t.as_secs_f64()) else {
                continue;
            };
            // Nothing changes at the very start.
            let time = if time > 0.0 { time } else { f64::NEG_INFINITY };
            names.pop_if(|(from, _)| *from == time);
            let name = singers.at(line).unwrap_or(artist);
            if names.last().is_none_or(|(_, last)| *last != name) {
                names.push((time, name));
            }
        }
        Self(names.into_iter().map(|(t, n)| (t, n.to_owned())).collect())
    }

    /// Whose turn it is at `now`.
    fn at(&self, now: f64) -> Turn<'_> {
        let next = self.0.partition_point(|(from, _)| *from <= now).max(1);
        let (from, name) = &self.0[next - 1];
        Turn {
            name,
            from: *from,
            until: self.0.get(next).map_or(f64::INFINITY, |(from, _)| *from),
            before: next.checked_sub(2).map(|i| self.0[i].1.as_str()),
        }
    }
}

impl Turn<'_> {
    fn seconds(&self) -> f64 {
        self.until - self.from.max(0.0)
    }

    /// When the name starts to fade out, and how long that takes.
    fn leaves(&self) -> (f64, f64) {
        let seconds = SIGNATURE_LEAVES.min(self.seconds() * SIGNATURE_LEAVES_SHARE);
        (self.until - seconds, seconds)
    }

    /// Time it takes to write the name when the pen needs `seconds` for it at its usual pace.
    fn writing(&self, seconds: f64) -> Timing {
        let longest = SIGNATURE_WRITING.min(self.seconds() * SIGNATURE_WRITING_SHARE);
        Timing::new(self.from, seconds.min(longest))
    }
}

/// Signs the page at opacity `alpha`: with the performer of the line being sung when the
/// performers of these lyrics are known, else with the artist.
fn sign(painter: &Painter, sheet: &Sheet, view: &View, lyrics: &Lyrics, artist: &str, alpha: f32) {
    let signatures = view.singers.map(|singers| {
        let mut hasher = DefaultHasher::new();
        (artist, singers).hash(&mut hasher);
        hash_lyrics(lyrics, &mut hasher);
        kept(painter, "handwritten-signatures", hasher.finish(), || {
            let fits = singers.fits(lyrics);
            fits.then(|| Signatures::new(singers, lyrics, artist))
        })
    });
    let paint = |name: &str, alpha: f32| {
        if let Some(name) = signature(painter, sheet, name) {
            paint_signature(painter, sheet, &name, alpha);
        }
    };
    let Some(signatures) = signatures.as_deref().and_then(Option::as_ref) else {
        paint(artist, alpha);
        return;
    };
    let now = view.player.elapsed().as_secs_f64();
    let turn = signatures.at(now);
    if !view.motion {
        let shown = ramp(now, turn.from, SIGNATURE_FADE.min(turn.seconds()));
        if let Some(before) = turn.before.filter(|_| shown < 1.0) {
            paint(before, alpha * (1.0 - shown));
            keep_writing(painter, view);
        }
        paint(turn.name, alpha * shown);
        return;
    }
    let Some(mut name) = signature(painter, sheet, turn.name) else {
        return;
    };
    if now < turn.from + SIGNATURE_WRITING {
        let row = [shown_letters(&name)];
        let time = turn.writing(f64::from(strokes(&row)) / PEN_SPEED);
        let progress = time.progress(now);
        if progress < 1.0 {
            keep_writing(painter, view);
            let Some(written) = written_rows(&row, progress, name.size).pop() else {
                return;
            };
            name.galley = written;
        }
    }
    let (leaves, seconds) = turn.leaves();
    if now >= leaves {
        keep_writing(painter, view);
    }
    let left = ramp(now, leaves, seconds);
    paint_signature(painter, sheet, &name, alpha * (1.0 - left));
}

/// `name` laid out as a signature, unless it is blank.
fn signature(painter: &Painter, sheet: &Sheet, name: &str) -> Option<Heading> {
    if name.trim().is_empty() {
        return None;
    }
    let text = format!("~ {name}");
    let width = sheet.page.width();
    let sizes = [sheet.signature_size, sheet.signature_size * MIN_HEADING];
    Some(Heading::new(painter, &text, handwriting, sizes, width, INK))
}

/// The row of a heading without the letters past its end, on which the pen would spend time
/// unseen.
fn shown_letters(heading: &Heading) -> Arc<Galley> {
    let mut galley = Arc::clone(&heading.galley);
    if heading.is_cut() {
        let end = heading.shown_width();
        for PlacedRow { row, .. } in &mut Arc::make_mut(&mut galley).rows {
            Arc::make_mut(row).glyphs.retain(|g| g.pos.x < end);
        }
    }
    galley
}

/// Paints a signature at the page's bottom right at opacity `alpha`. One written in part has the
/// place of the whole.
fn paint_signature(painter: &Painter, sheet: &Sheet, name: &Heading, alpha: f32) {
    let x = sheet.page.right() - name.shown_width();
    let pos = Pos2::new(x, sheet.signature - baseline(&name.galley));
    name.paint(painter, pos, QUIET_ALPHA * alpha);
}

/// The date and time at the bottom right at opacity `alpha`.
fn paint_clock(painter: &Painter, sheet: &Sheet, unit: f32, view: &View, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let text = view.now.format("%a %-d %b  %H:%M").to_string();
    let size = unit * CLOCK_SIZE * view.sizes.clock;
    let galley = fit_text(painter, &text, display_light, size, sheet.clock_width, INK);
    let x = sheet.right - galley.size().x;
    let pos = Pos2::new(x, sheet.footer - baseline(&galley));
    painter.galley_with_override_text_color(pos, galley, with_alpha(INK, QUIET_ALPHA * alpha));
}

/// The title and artist written large as the song starts, for a song without lyrics.
fn paint_title_page(
    painter: &Painter,
    sheet: &Sheet,
    unit: f32,
    view: &View,
    song: &SongInfo,
    alpha: f32,
) {
    let area = sheet.page;
    let words = Words::measure(painter, &song.title);
    let artist_size = |title: f32| (unit * 0.08 * view.sizes.artist).min(title * 0.75);
    // On one line down to the smallest size, and only then wrapped.
    let whole = words.row_width(&(0..words.words.len())) / MEASURE_SIZE + OVERHANG;
    let mut size = (unit * 0.19 * view.sizes.title)
        .min(area.width() / whole)
        .max(unit * MIN_TITLE);
    let rows = loop {
        let rows = words.wrap((area.width() / size - OVERHANG) * MEASURE_SIZE);
        let wide = (words.widest(&rows) / MEASURE_SIZE + OVERHANG) * size > area.width();
        if (!wide
            && rows.len() as f32 * size * ROW_PITCH + artist_size(size) * 1.3 <= area.height())
            || size < 8.0
        {
            break rows;
        }
        size *= 0.95;
    };
    let artist_size = artist_size(size);
    let artist = fit_text(
        painter,
        &song.artist,
        handwriting,
        artist_size,
        area.width(),
        INK,
    );
    let mut y = area.top();
    let title: Vec<Arc<Galley>> = rows
        .iter()
        .map(|row| lay_out(painter, &words.text(row), size))
        .collect();
    let by = |line: &[Arc<Galley>]| strokes(line) as f64 / PEN_SPEED;
    let artist = [artist];
    let title_time = Timing::new(0.0, by(&title));
    let artist_time = Timing::new(title_time.written + TITLE_REST, by(&artist));
    let now = view.player.elapsed().as_secs_f64();
    paint_line(
        painter,
        Pos2::new(area.left(), y),
        &title,
        size,
        view.motion,
        now,
        title_time,
        alpha,
    );
    y += title.len() as f32 * size * ROW_PITCH;
    let artist_size = artist[0].rows.first().map_or(size, |r| r.height()) / 1.26;
    let pos = Pos2::new(area.left(), y);
    paint_line(
        painter,
        pos,
        &artist,
        artist_size,
        view.motion,
        now,
        artist_time,
        alpha * QUIET_ALPHA,
    );
    let moving = if view.motion {
        now < artist_time.written
    } else {
        [title_time, artist_time]
            .iter()
            .any(|t| t.moving(now, false))
    };
    if moving {
        keep_writing(painter, view);
    }
}

/// Asks for the next frame at once while the pen moves.
pub(super) fn keep_writing(painter: &Painter, view: &View) {
    if view.player.state == PlayState::Playing {
        painter.ctx().request_repaint();
    }
}

fn lay_out(painter: &Painter, text: &str, size: f32) -> Arc<Galley> {
    painter.layout_no_wrap(text.to_owned(), handwriting(size), INK)
}

/// Paints one row whose line box, one [`ROW_PITCH`] tall, starts at `pos`.
fn paint_row(painter: &Painter, pos: Pos2, galley: Arc<Galley>, size: f32, alpha: f32) {
    // Caveat's own line box is taller than the pitch.
    let lift = (galley.size().y - size * ROW_PITCH) / 2.0;
    let shape = TextShape::new(pos - Vec2::new(0.0, lift), galley, INK);
    painter.add(shape.with_opacity_factor(alpha));
}

/// Paints a line of `rows` from `pos` down as far as it is written at `now`, or whole and
/// fading in when nothing should move.
#[allow(clippy::too_many_arguments)]
fn paint_line(
    painter: &Painter,
    pos: Pos2,
    rows: &[Arc<Galley>],
    size: f32,
    motion: bool,
    now: f64,
    time: Timing,
    alpha: f32,
) {
    let mut alpha = alpha * time.strength(now);
    if !motion {
        alpha *= time.still_fade(now);
    }
    if alpha <= 0.0 {
        return;
    }
    let progress = if motion { time.progress(now) } else { 1.0 };
    for (i, galley) in written_rows(rows, progress, size).into_iter().enumerate() {
        let down = i as f32 * size * ROW_PITCH;
        paint_row(painter, pos + Vec2::new(0.0, down), galley, size, alpha);
    }
}

/// The rows of a line as far as the share `progress` of it is written.
fn written_rows(rows: &[Arc<Galley>], progress: f32, size: f32) -> Vec<Arc<Galley>> {
    if progress >= 1.0 {
        return rows.to_vec();
    }
    let mut left = progress * strokes(rows);
    let mut out = Vec::with_capacity(rows.len());
    for galley in rows {
        if left <= 0.0 {
            break;
        }
        let row_strokes = strokes(std::slice::from_ref(galley));
        out.push(if left < row_strokes {
            Arc::new(partly_written(galley, left / row_strokes, size))
        } else {
            Arc::clone(galley)
        });
        left -= row_strokes;
    }
    out
}

/// Time the pen spends on a letter, about 1 for an average one: wide letters take longer, and
/// it rests a little between words and after punctuation. `advance` is relative to the font size.
fn stroke(chr: char, advance: f32) -> f32 {
    match chr {
        c if c.is_whitespace() => 0.8,
        ',' | '.' | ';' | ':' | '!' | '?' | '…' => 1.3,
        _ => 0.55 + advance * 1.1,
    }
}

fn glyph_stroke(glyph: &Glyph) -> f32 {
    stroke(
        glyph.chr,
        glyph.advance_width / glyph.font_height.max(1.0) * 1.26,
    )
}

/// Strokes it takes to write rows laid out one per galley, with the moves to the next row.
fn strokes(rows: &[Arc<Galley>]) -> f32 {
    rows.iter()
        .flat_map(|g| g.rows.iter())
        .map(|r| 0.5 + r.glyphs.iter().map(glyph_stroke).sum::<f32>())
        .sum()
}

/// Where the pen is along a row after the share `progress` of its strokes. `glyphs` holds each
/// letter's strokes and the positions it starts and ends at.
fn pen_position(glyphs: &[(f32, f32, f32)], progress: f32) -> f32 {
    let mut left = glyphs.iter().map(|g| g.0).sum::<f32>() * progress.clamp(0.0, 1.0);
    for &(strokes, start, end) in glyphs {
        if left < strokes {
            return lerp(start, end, left / strokes);
        }
        left -= strokes;
    }
    glyphs.last().map_or(0.0, |g| g.2)
}

/// A one-row galley with the letters written so far. Whole letters keep their shapes, so
/// nothing that reaches past a letter's own space is cut off; those at the pen fade out along
/// a slanted edge.
fn partly_written(galley: &Galley, progress: f32, size: f32) -> Galley {
    let mut out = galley.clone();
    for PlacedRow { row, .. } in &mut out.rows {
        let row = Arc::make_mut(row);
        let timed: Vec<_> = row
            .glyphs
            .iter()
            .map(|g| (glyph_stroke(g), g.pos.x, g.pos.x + g.advance_width))
            .collect();
        // The edge starts before the row's first ink and ends past its last.
        let edge = pen_position(&timed, progress)
            + size * lerp(-OVERHANG, OVERHANG + PEN_SOFTNESS, progress);
        let soft = size * PEN_SOFTNESS;
        let whole = std::mem::take(&mut row.visuals.mesh);
        let mut mesh = Mesh::with_texture(whole.texture_id);
        for glyph in &mut row.glyphs {
            let first = glyph.first_vertex as usize;
            glyph.first_vertex = mesh.vertices.len() as u32;
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            let Some(quad) = whole.vertices.get(first..first + 4) else {
                continue;
            };
            let baseline = glyph.pos.y;
            let written = |pos: Pos2| {
                let along = pos.x - SLANT * (baseline - pos.y);
                ((edge - along) / soft).clamp(0.0, 1.0)
            };
            add_quad(&mut mesh, quad, [8, 1], |v| {
                v.color.gamma_multiply(written(v.pos))
            });
        }
        row.visuals.glyph_index_start = 0;
        row.visuals.glyph_vertex_range = 0..mesh.vertices.len();
        row.visuals.mesh = mesh;
    }
    out.num_vertices = out.rows.iter().map(|r| r.visuals.mesh.vertices.len()).sum();
    out.num_indices = out.rows.iter().map(|r| r.visuals.mesh.indices.len()).sum();
    out
}

/// Adds a letter's quad (top left, top right, bottom left, bottom right) in the colours
/// `colour` gives for its points, which have the quad's own colours blended, cut into columns
/// and rows where they differ. A clear one is left out.
fn add_quad(
    mesh: &mut Mesh,
    quad: &[Vertex],
    [columns, rows]: [u32; 2],
    colour: impl Fn(&Vertex) -> Color32,
) {
    let corners: Vec<Color32> = quad.iter().map(&colour).collect();
    let even = corners.iter().all(|c| *c == corners[0]);
    let clear = corners.iter().all(|c| *c == Color32::TRANSPARENT);
    if clear && rows == 1 {
        return;
    }
    let (columns, rows) = if even && rows == 1 {
        (1, 1)
    } else {
        (columns, rows)
    };
    let between = |a: &Vertex, b: &Vertex, t: f32| Vertex {
        pos: a.pos.lerp(b.pos, t),
        uv: a.uv.lerp(b.uv, t),
        color: a.color.lerp_to_gamma(b.color, t),
    };
    let base = mesh.vertices.len() as u32;
    for i in 0..=columns {
        let t = i as f32 / columns as f32;
        let (top, bottom) = (
            between(&quad[0], &quad[1], t),
            between(&quad[2], &quad[3], t),
        );
        for j in 0..=rows {
            let mut vertex = between(&top, &bottom, j as f32 / rows as f32);
            vertex.color = colour(&vertex);
            mesh.vertices.push(vertex);
        }
    }
    add_grid(mesh, base, columns, rows);
}

/// Adds the triangles of a grid of vertices from `base` on, stored column by column.
pub(super) fn add_grid(mesh: &mut Mesh, base: u32, columns: u32, rows: u32) {
    for i in 0..columns {
        for j in 0..rows {
            let v = base + i * (rows + 1) + j;
            let right = v + rows + 1;
            mesh.add_triangle(v, right, v + 1);
            mesh.add_triangle(right, right + 1, v + 1);
        }
    }
}

/// A row's galley with the ink `ink` gives at each point.
fn recoloured(galley: &Galley, ink: impl Fn(Pos2) -> Color32) -> Galley {
    let mut out = galley.clone();
    for PlacedRow { row, .. } in &mut out.rows {
        let row = Arc::make_mut(row);
        let whole = std::mem::take(&mut row.visuals.mesh);
        let mut mesh = Mesh::with_texture(whole.texture_id);
        for glyph in &mut row.glyphs {
            let first = glyph.first_vertex as usize;
            glyph.first_vertex = mesh.vertices.len() as u32;
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            if let Some(quad) = whole.vertices.get(first..first + 4) {
                add_quad(&mut mesh, quad, [8, 10], |v| ink(v.pos));
            }
        }
        row.visuals.glyph_index_start = 0;
        row.visuals.glyph_vertex_range = 0..mesh.vertices.len();
        row.visuals.mesh = mesh;
    }
    out.num_vertices = out.rows.iter().map(|r| r.visuals.mesh.vertices.len()).sum();
    out.num_indices = out.rows.iter().map(|r| r.visuals.mesh.indices.len()).sum();
    out
}

/// A pseudo-random number from -1 to 1, the same for the same arguments.
pub(super) fn noise(seed: u32, i: i32) -> f32 {
    let mut h = seed ^ (i as u32).wrapping_mul(0x9E37_79B1);
    h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 13)).wrapping_mul(0xC2B2_AE3D);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 32767.5 - 1.0
}

/// [`noise`] changing smoothly along `t`.
fn wobble(seed: u32, t: f32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let f = f * f * (3.0 - 2.0 * f);
    lerp(noise(seed, i as i32), noise(seed, i as i32 + 1), f)
}

/// One row's highlighter stroke, uneven like one drawn by hand. Positions are relative to the
/// start of the row's baseline and in units of the font size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stroke {
    /// Decides the unevenness.
    seed: u32,
    /// Where the marker is.
    end: f32,
}

impl Stroke {
    /// The stroke along a row `width` long with the share `progress` drawn.
    fn new(seed: u32, width: f32, progress: f32) -> Self {
        // Quick off the mark, slowing towards the end.
        let drawn = 1.0 - (1.0 - progress.clamp(0.0, 1.0)).powf(1.5);
        Self {
            seed,
            end: lerp(-MARK_REACH, width + MARK_REACH, drawn),
        }
    }

    /// Top and bottom at `x`.
    fn edges(self, x: f32) -> [f32; 2] {
        let tilt = noise(self.seed, 1) * 0.006 * (x - 4.0).clamp(-4.0, 6.0);
        let edge = |salt: u32, by: f32| wobble(self.seed ^ salt, x * 0.7) * by;
        [
            -MARK_ABOVE + tilt + edge(0x51, 0.02),
            MARK_BELOW + tilt + edge(0xA7, 0.016),
        ]
    }

    /// Left and right end at the share `v` of the way down.
    fn ends(self, v: f32) -> [f32; 2] {
        let round = (2.0 * v - 1.0).abs().powi(5) * 0.05;
        let ragged = |salt: u32| wobble(self.seed ^ salt, v * 4.0) * 0.025 + round;
        let left = -MARK_REACH + ragged(0x3D);
        [left, (self.end - ragged(0xE3)).max(left)]
    }

    /// How much of the stroke is at a point, from 0 outside it to 1.
    fn cover(self, at: Vec2) -> f32 {
        const SOFT: f32 = 0.03;
        let [top, bottom] = self.edges(at.x);
        let v = ((at.y - top) / (bottom - top)).clamp(0.0, 1.0);
        let [left, right] = self.ends(v);
        let inside = (at.x - left)
            .min(right - at.x)
            .min(at.y - top)
            .min(bottom - at.y);
        (inside / SOFT + 0.5).clamp(0.0, 1.0)
    }

    /// The stroke for a row at `size`. The marker leaves more ink where it stops and starts, and
    /// faint streaks along the stroke.
    fn trace(self, size: f32, pixel: f32) -> Trace {
        const ROWS: u32 = Trace::ROWS;
        let columns = ((self.end + MARK_REACH) / 0.12).ceil().max(4.0) as u32 + 2;
        // The outermost vertices are clear and a pixel out, for a smooth edge.
        let soft = pixel.max(size * 0.012) / size;
        let mut points = Vec::with_capacity(((columns + 1) * (ROWS + 1)) as usize);
        for i in 0..=columns {
            for j in 0..=ROWS {
                let v = (j as f32 - 1.0).clamp(0.0, (ROWS - 2) as f32) / (ROWS - 2) as f32;
                let u = (i as f32 - 1.0).clamp(0.0, (columns - 2) as f32) / (columns - 2) as f32;
                let [left, right] = self.ends(v);
                let mut x = lerp(left, right, u);
                let [top, bottom] = self.edges(x);
                let mut y = lerp(top, bottom, v);
                x += match i {
                    0 => -soft,
                    i if i == columns => soft,
                    _ => 0.0,
                };
                y += match j {
                    0 => -soft,
                    ROWS => soft,
                    _ => 0.0,
                };
                let edge = i == 0 || i == columns || j == 0 || j == ROWS;
                let near = (x - left).min(right - x).max(0.0);
                let dense = (1.0 - near / 0.22).clamp(0.0, 1.0).powi(2);
                let streak = 0.025 * wobble(self.seed ^ 0x77, v * 7.0);
                let ink = lerp(MARK_ALPHA + streak, MARK_DENSE, dense);
                let ink = if edge { 0.0 } else { ink };
                points.push((Vec2::new(x, y) * size, ink));
            }
        }
        Trace { points, columns }
    }
}

/// A row's highlighter stroke without its place on the page, its colour and its opacity.
#[derive(Clone)]
struct Trace {
    /// Where its vertices are from the start of the row's baseline, and how much ink is there,
    /// column by column.
    points: Vec<(Vec2, f32)>,
    columns: u32,
}

impl Trace {
    const ROWS: u32 = 9;

    /// The stroke in `colour` at opacity `alpha`, for a row whose baseline starts at `origin`.
    fn mesh(&self, origin: Pos2, colour: Color32, alpha: f32) -> Mesh {
        let mut mesh = Mesh::default();
        mesh.reserve_vertices(self.points.len());
        mesh.reserve_triangles((2 * self.columns * Self::ROWS) as usize);
        for &(at, ink) in &self.points {
            mesh.colored_vertex(origin + at, with_alpha(colour, ink * alpha));
        }
        add_grid(&mut mesh, 0, self.columns, Self::ROWS);
        mesh
    }
}

/// A highlighted row of the flow, with everything its parts depend on. Rows with a finished
/// stroke are kept from one frame to the next, as both parts stay the same while they rest.
#[derive(Clone)]
struct MarkedRow {
    /// Its step, and its number among the rows of the step.
    place: (usize, usize),
    stroke: Stroke,
    size: f32,
    /// Size of a pixel, for the edge of the stroke.
    pixel: f32,
    trace: Trace,
    /// The writing in its own ink. A new texture for the letters comes with new galleys, and as
    /// long as this one is held, no other can have its address.
    plain: Arc<Galley>,
    /// How far the highlighter has not faded, from 0 to 1.
    fade: f32,
    /// The writing in the ink it has on the stroke.
    inked: Arc<Galley>,
}

impl MarkedRow {
    /// The row with the parts of `before`, the same row in the last frame, that are still right.
    fn new(
        before: Option<Self>,
        place: (usize, usize),
        stroke: Stroke,
        plain: &Arc<Galley>,
        size: f32,
        fade: f32,
        pixel: f32,
    ) -> Self {
        let (trace, inked) = before
            .filter(|b| b.stroke == stroke && b.size == size)
            .map_or((None, None), |b| {
                let is_inked = Arc::ptr_eq(&b.plain, plain) && b.fade == fade;
                (
                    (b.pixel == pixel).then_some(b.trace),
                    is_inked.then_some(b.inked),
                )
            });
        let ink = || {
            let base = baseline(plain);
            Arc::new(recoloured(plain, |at| {
                let cover = stroke.cover(Vec2::new(at.x, at.y - base) / size);
                mix(MARKED_INK, INK, cover * fade)
            }))
        };
        Self {
            place,
            stroke,
            size,
            pixel,
            trace: trace.unwrap_or_else(|| stroke.trace(size, pixel)),
            plain: Arc::clone(plain),
            fade,
            inked: inked.unwrap_or_else(ink),
        }
    }
}

/// How far a change of `seconds` starting at `from` has come at `now`, eased from 0 to 1.
pub(super) fn ramp(now: f64, from: f64, seconds: f64) -> f32 {
    if now < from {
        0.0
    } else if now >= from + seconds {
        1.0
    } else {
        ease(((now - from) / seconds) as f32)
    }
}

/// What happens to a line when, in seconds into the song. Changes that never come are at
/// infinity.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timing {
    start: f64,
    written: f64,
    /// When the next line is sung, and how long this one takes to fade.
    over: f64,
    fade: f64,
    /// When it clears off the page, and how long that takes.
    leaves: f64,
    clear: f64,
}

impl Timing {
    fn new(start: f64, seconds: f64) -> Self {
        Self {
            start,
            written: start + seconds,
            over: f64::INFINITY,
            fade: FADE,
            leaves: f64::INFINITY,
            clear: CLEAR,
        }
    }

    /// Share of the line written at `now`.
    fn progress(self, now: f64) -> f32 {
        if now >= self.written {
            return 1.0;
        }
        ((now - self.start) / (self.written - self.start)).clamp(0.0, 1.0) as f32
    }

    /// Opacity of the ink.
    fn strength(self, now: f64) -> f32 {
        if now < self.start {
            return 0.0;
        }
        let level = lerp(1.0, SUNG_ALPHA, ramp(now, self.over, self.fade));
        level * (1.0 - ramp(now, self.leaves, self.clear))
    }

    /// Seconds the line takes to appear: written with `motion`, else faded in whole.
    fn appearing(self, motion: bool) -> f64 {
        let writing = self.written - self.start;
        if motion {
            writing
        } else {
            writing.min(STILL_FADE)
        }
    }

    /// Opacity of the line while it appears whole, without motion.
    fn still_fade(self, now: f64) -> f32 {
        ramp(now, self.start, self.appearing(false))
    }

    /// Whether anything about the line changes at `now`, shown with `motion` or without.
    fn moving(self, now: f64, motion: bool) -> bool {
        [
            (self.start, self.appearing(motion)),
            (self.over, self.fade),
            (self.leaves, self.clear),
        ]
        .iter()
        .any(|&(from, seconds)| (from..from + seconds).contains(&now))
    }
}

/// Seconds lines take to clear when the next step comes `room` seconds later.
fn clear_time(room: f64) -> f64 {
    (room * CLEAR_SHARE).min(CLEAR)
}

/// Schedules every line of synced lyrics to be written as it is sung, a touch early. A page
/// clears just before the next one's first line.
fn live_timings(steps: &[Step], pages: &[Range<usize>], strokes: &[f64]) -> Vec<Timing> {
    let start = |k: usize| {
        steps
            .get(k)
            .map_or(f64::INFINITY, |s| (s.time - LIVE_LEAD).max(0.0))
    };
    let mut timings = Vec::with_capacity(strokes.len());
    for page in pages {
        let last = page.end - 1;
        let next = start(last + 1);
        let clear = clear_time(next - start(last));
        for k in page.clone() {
            let total: f64 = strokes[steps[k].lines.clone()].iter().sum();
            let room = steps[k].over - LIVE_LEAD - start(k);
            let seconds = (total / PEN_SPEED)
                .min(room * WRITING_SHARE)
                .max(MIN_WRITING)
                .min(room * MAX_LIVE_SHARE)
                .max(0.0);
            let mut at = start(k);
            for i in steps[k].lines.clone() {
                let share = seconds * strokes[i] / total.max(f64::EPSILON);
                timings.push(Timing {
                    over: start(k + 1),
                    fade: ((start(k + 2) - start(k + 1)) * 0.4).min(FADE),
                    leaves: next - clear,
                    clear,
                    ..Timing::new(at, share)
                });
                at += share;
            }
        }
    }
    timings
}

/// Schedules unsynced lyrics, one line a step: the pages share out the song by their lines, and
/// each is written from top to bottom as it starts. Without a duration only the first page is.
fn plain_timings(pages: &[Range<usize>], strokes: &[f64], duration: Option<f64>) -> Vec<Timing> {
    let lines = strokes.len().max(1) as f64;
    let at = |line: usize| match duration {
        Some(duration) => duration * line as f64 / lines,
        None if line == 0 => 0.0,
        None => f64::INFINITY,
    };
    let mut timings = Vec::with_capacity(strokes.len());
    for page in pages {
        let total: f64 = strokes[page.clone()].iter().sum();
        let mut start = at(page.start);
        let end = at(page.end);
        let clear = clear_time(end - start);
        let seconds = (total / PEN_SPEED).min((end - start) * WRITING_SHARE);
        for i in page.clone() {
            let mut timing = Timing::new(start, seconds * strokes[i] / total.max(f64::EPSILON));
            start = timing.written;
            if page.end < strokes.len() {
                timing.leaves = end - clear;
                timing.clear = clear;
            }
            timings.push(timing);
        }
    }
    timings
}

/// A piece of text that stays on one row.
#[derive(Clone, Debug, PartialEq)]
struct Word {
    text: String,
    /// Width at [`MEASURE_SIZE`].
    width: f32,
    /// Whether a space separates it from the word before.
    spaced: bool,
}

/// A line of text measured for wrapping. Widths are at [`MEASURE_SIZE`] throughout.
#[derive(Clone, Debug, PartialEq)]
struct Words {
    words: Vec<Word>,
    space: f32,
}

impl Words {
    fn measure(painter: &Painter, text: &str) -> Self {
        let font = handwriting(MEASURE_SIZE);
        Self::new(text, |t| {
            painter
                .layout_no_wrap(t.to_owned(), font.clone(), INK)
                .size()
                .x
        })
    }

    fn new(text: &str, width: impl Fn(&str) -> f32) -> Self {
        let words = split_words(text)
            .into_iter()
            .map(|(text, spaced)| Word {
                width: width(&text),
                text,
                spaced,
            })
            .collect();
        Self {
            words,
            space: (width("n n") - width("nn")).max(0.0),
        }
    }

    fn row_width(&self, row: &Range<usize>) -> f32 {
        self.words[row.clone()]
            .iter()
            .enumerate()
            .map(|(i, w)| w.width + if i > 0 && w.spaced { self.space } else { 0.0 })
            .sum()
    }

    fn widest(&self, rows: &[Range<usize>]) -> f32 {
        rows.iter().map(|r| self.row_width(r)).fold(0.0, f32::max)
    }

    fn text(&self, row: &Range<usize>) -> String {
        let mut out = String::new();
        for (i, word) in self.words[row.clone()].iter().enumerate() {
            if i > 0 && word.spaced {
                out.push(' ');
            }
            out.push_str(&word.text);
        }
        out
    }

    /// Fills rows up to `width`; a word wider than that gets a row of its own.
    fn fill(&self, width: f32) -> Vec<Range<usize>> {
        let mut rows = Vec::new();
        let mut start = 0;
        for i in 1..self.words.len() {
            if self.row_width(&(start..i + 1)) > width {
                rows.push(start..i);
                start = i;
            }
        }
        if !self.words.is_empty() {
            rows.push(start..self.words.len());
        }
        rows
    }

    /// Wraps into as few rows as `width` allows, of lengths as even as they can be, so no word
    /// is left alone on the last one.
    fn wrap(&self, width: f32) -> Vec<Range<usize>> {
        let filled = self.fill(width);
        let (count, n) = (filled.len(), self.words.len());
        if count < 2 {
            return filled;
        }
        // For each number of rows, the least sum of squared widths that lays out the first
        // `end` words, and where the last of those rows starts.
        let mut best = vec![vec![(f32::INFINITY, 0); n + 1]; count + 1];
        best[0][0].0 = 0.0;
        for rows in 1..=count {
            for end in rows..=n {
                for start in (rows - 1..end).rev() {
                    let row = self.row_width(&(start..end));
                    if row > width && end - start > 1 {
                        break;
                    }
                    let cost = best[rows - 1][start].0 + row * row;
                    if cost < best[rows][end].0 {
                        best[rows][end] = (cost, start);
                    }
                }
            }
        }
        let mut end = n;
        let mut rows: Vec<_> = (1..=count)
            .rev()
            .map(|row| {
                let start = best[row][end].1;
                let range = start..end;
                end = start;
                range
            })
            .collect();
        rows.reverse();
        rows
    }
}

/// Splits text at spaces, and between the characters of scripts written without them.
fn split_words(text: &str) -> Vec<(String, bool)> {
    let unspaced = |c: char| {
        matches!(c as u32,
            0x2E80..=0x2FFF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
    };
    let mut words: Vec<(String, bool)> = Vec::new();
    for part in text.split_whitespace() {
        let mut spaced = true;
        let mut previous_unspaced = false;
        for c in part.chars() {
            let own = unspaced(c);
            // Closing punctuation stays with the character before it.
            if spaced || own || (previous_unspaced && c.is_alphanumeric()) {
                words.push((c.to_string(), spaced));
            } else if let Some((word, _)) = words.last_mut() {
                word.push(c);
            }
            previous_unspaced = own;
            spaced = false;
        }
    }
    words
}

/// Lines sung together: one, or several sharing a time, such as a line and its translation.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    lines: Range<usize>,
    /// When it is sung, and when that ends: at the next step, or before it at a gap.
    time: f64,
    over: f64,
    /// Whether it begins a stanza.
    opens: bool,
}

/// The lines with words and the steps they make, from source lines with their times. Without
/// times every line is a step of its own.
fn read_steps<'a>(
    source: impl Iterator<Item = (Option<f64>, &'a str)>,
) -> (Vec<String>, Vec<Step>) {
    let mut lines: Vec<String> = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut opens = true;
    for (time, text) in source {
        let at = time.unwrap_or(0.0);
        if let Some(last) = steps.last_mut() {
            last.over = last
                .over
                .min(if at > last.time { at } else { f64::INFINITY });
        }
        let text = text.trim();
        if text.is_empty() {
            opens = true;
            continue;
        }
        let i = lines.len();
        lines.push(text.to_owned());
        match steps
            .last_mut()
            .filter(|s| time.is_some_and(|t| t <= s.time))
        {
            Some(step) => step.lines.end = i + 1,
            None => steps.push(Step {
                lines: i..i + 1,
                time: at,
                over: f64::INFINITY,
                opens,
            }),
        }
        opens = false;
    }
    (lines, steps)
}

/// Height of a line of `rows` rows with the space after it, relative to the font size.
fn line_height(rows: usize) -> f32 {
    rows as f32 * ROW_PITCH + LINE_GAP
}

/// Breaks steps of these `heights` into pages no taller than `room`, unless a single step is.
/// Pages end with stanzas and hold several steps where they can. With `clear_of_last` they break
/// where the next page's first step stays above the place of the last step, where the eye is.
/// Also returns how far from ideal the pages are, on a scale that grows with their number.
fn paginate(
    heights: &[f32],
    opens: &[bool],
    room: f32,
    clear_of_last: bool,
) -> (Vec<Range<usize>>, f32) {
    let n = heights.len();
    let clears =
        |from: usize, to: usize| heights[to] <= heights[from..to - 1].iter().sum::<f32>() + 0.01;
    // The least cost of the first `to` steps, and where their last page starts.
    let mut best = vec![(f32::INFINITY, 0); n + 1];
    best[0].0 = 0.0;
    for to in 1..=n {
        for from in to.saturating_sub(PAGE_STEPS)..to {
            let steps = to - from;
            if steps > 1 && heights[from..to].iter().sum::<f32>() > room {
                continue;
            }
            let mut cost = 1.0 + 0.1 * (PAGE_STEPS - steps).pow(2) as f32;
            cost += 0.8 * opens[from + 1..to].iter().filter(|o| **o).count() as f32;
            if to < n && !opens[to] {
                cost += 0.6;
            }
            if steps == 1 {
                cost += 1.5;
            }
            if clear_of_last && to < n && !clears(from, to) {
                cost += 10.0;
            }
            // On a tie the earlier page is the fuller one.
            if best[from].0 + cost <= best[to].0 {
                best[to] = (best[from].0 + cost, from);
            }
        }
    }
    let mut pages = Vec::new();
    let mut to = n;
    while to > 0 {
        let from = best[to].1;
        pages.push(from..to);
        to = from;
    }
    pages.reverse();
    (pages, best[n].0)
}

/// A step's lines wrapped at one font size.
#[derive(Clone, Debug)]
struct Setting {
    rows: Vec<Vec<Range<usize>>>,
    size: f32,
}

impl Setting {
    /// Wraps the lines of a step at `size`, or smaller when they would be taller than `room` or
    /// a word wider. Lines keep clear of the right edge by the reach of their letters.
    fn new(words: &[Words], room: Vec2, mut size: f32) -> Self {
        loop {
            let width = (room.x / size - OVERHANG) * MEASURE_SIZE;
            let rows: Vec<_> = words.iter().map(|w| w.wrap(width)).collect();
            let set = Self { rows, size };
            let lines = words.iter().zip(&set.rows);
            let widest = lines.map(|(w, r)| w.widest(r)).fold(0.0, f32::max);
            let fits = (widest / MEASURE_SIZE + OVERHANG) * size <= room.x + 0.01;
            if (fits && set.height() - LINE_GAP * size <= room.y) || size < 1.0 {
                return set;
            }
            size *= 0.95;
        }
    }

    /// Height with the space after it.
    fn height(&self) -> f32 {
        let lines = self.rows.iter().map(|r| line_height(r.len()));
        lines.sum::<f32>() * self.size
    }
}

/// The font sizes to choose from for a song.
fn sizes(largest: f32) -> impl Iterator<Item = f32> {
    std::iter::successors(Some(largest), |s| Some(s * 0.96))
        .take_while(move |s| *s >= largest * MIN_SIZE)
}

/// The lyrics laid out over pages at one font size for the whole song.
#[derive(Clone, Debug)]
struct Book {
    /// The rows of each line, and its own font size when it is too long for the common one.
    rows: Vec<(Vec<String>, f32)>,
    pages: Vec<Range<usize>>,
    /// Distance of each line from the top of its page.
    offsets: Vec<f32>,
    timings: Vec<Timing>,
}

impl Book {
    /// Chooses the font size from `largest` down to [`MIN_SIZE`] of it by the best trade of
    /// size for full pages.
    fn new(steps: &[Step], words: &[Words], area: Vec2, largest: f32, synced: bool) -> Self {
        let opens: Vec<bool> = steps.iter().map(|s| s.opens).collect();
        let lay = |size: f32| {
            let set: Vec<_> = steps
                .iter()
                .map(|s| Setting::new(&words[s.lines.clone()], area, size))
                .collect();
            let heights: Vec<f32> = set.iter().map(Setting::height).collect();
            let (pages, cost) = paginate(&heights, &opens, area.y + LINE_GAP * size, synced);
            (set, pages, cost)
        };
        let (_, (set, pages, _)) = sizes(largest)
            .map(|size| {
                let laid = lay(size);
                (size.powf(1.5) / laid.2.max(0.1), laid)
            })
            .reduce(|best, next| if next.0 > best.0 { next } else { best })
            .unwrap_or_else(|| (0.0, lay(largest)));

        let mut rows = Vec::with_capacity(words.len());
        let mut offsets = Vec::with_capacity(words.len());
        for page in &pages {
            let mut y = 0.0;
            for k in page.clone() {
                let Setting {
                    rows: wrapped,
                    size,
                } = &set[k];
                for (i, line) in steps[k].lines.clone().zip(wrapped) {
                    offsets.push(y);
                    y += line_height(line.len()) * size;
                    rows.push((line.iter().map(|r| words[i].text(r)).collect(), *size));
                }
            }
        }
        Self {
            rows,
            pages,
            offsets,
            timings: Vec::new(),
        }
    }
}

/// A step laid out for the flow, at its size while sung.
#[derive(Clone, Debug)]
struct Block {
    /// The rows of each of its lines.
    lines: Vec<Vec<String>>,
    size: f32,
    height: f32,
    /// Whether there is room for it above the line being sung.
    stays: bool,
    /// When it is sung, and how long the lines then take to move up.
    time: f64,
    glide: f64,
    /// When each of its lines is written.
    pens: Vec<Timing>,
    /// When each of its rows is highlighted.
    marks: Vec<Timing>,
}

/// Synced lyrics with the step being sung at a fixed height, the one before it above and the
/// next one below, written while this one is sung.
#[derive(Clone, Debug)]
struct Flow {
    blocks: Vec<Block>,
    /// Common font size of the steps, and the space between them.
    size: f32,
    gap: f32,
    /// Distance from the top of the page to the top of the step being sung.
    anchor: f32,
    /// Whether the step being sung stands out by a highlighter instead of its size.
    highlight: bool,
}

/// Distance from the top of a page of this `height` to the top of the line being sung.
fn anchor(largest: f32, height: f32) -> f32 {
    (largest * ABOVE).min(height * ABOVE_SHARE)
}

/// Baseline of a line of one row set at `size` at rest `anchor` below the top of `area`.
fn sung_baseline(painter: &Painter, area: Rect, anchor: f32, size: f32) -> f32 {
    // Measured with a space, which adds nothing to the font texture. Letters there would move the
    // later ones, and scaled writing looks minutely different from another place in it.
    let row = lay_out(painter, " ", size);
    let lift = (row.size().y - size * ROW_PITCH) / 2.0;
    let ppp = painter.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    snap(snap(area.top() + anchor) - lift) + baseline(&row)
}

/// Where a step is in the flow: its top from the top of the page, its scale and its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    step: usize,
    /// Steps below the fixed height, negative above it.
    distance: f32,
    top: f32,
    scale: f32,
    ink: f32,
}

impl Flow {
    /// Chooses the font size from `largest` down to [`MIN_SIZE`] of it by the best trade of
    /// size for lines that fit around the one being sung. Steps too tall for that at the common
    /// size get a smaller one of their own.
    fn new(
        steps: &[Step],
        words: &[Words],
        strokes: &[f64],
        area: Vec2,
        largest: f32,
        highlight: bool,
    ) -> Self {
        let side = if highlight { 1.0 } else { SIDE_SCALE };
        let anchor = anchor(largest, area.y);
        // A row at the least fits everywhere at this size.
        let rows = ROW_PITCH * (1.0 + side) + LINE_GAP + EDGE;
        let roomy = largest
            .min((area.y - anchor) / rows)
            .min(anchor / (ROW_PITCH * side + LINE_GAP));
        // Room for the step being sung and the next one, without the space between them.
        let below = |size: f32| area.y - anchor - (EDGE + LINE_GAP) * size;
        let set = |step: &Step, size: f32| {
            Setting::new(
                &words[step.lines.clone()],
                Vec2::new(area.x, f32::MAX),
                size,
            )
        };
        let height = |s: &Setting| s.height() - LINE_GAP * s.size;
        let above = |s: &Setting, size: f32| side * height(s) + LINE_GAP * size <= anchor;
        let lay = |size: f32| -> Vec<Setting> { steps.iter().map(|s| set(s, size)).collect() };
        let (_, size, mut set_steps) = sizes(roomy)
            .map(|size| {
                let laid = lay(size);
                let tight = (0..laid.len())
                    .filter(|&k| {
                        let next = laid.get(k + 1).map_or(0.0, |s| side * height(s));
                        !above(&laid[k], size) || height(&laid[k]) + next > below(size)
                    })
                    .count();
                let share = tight as f32 / laid.len().max(1) as f32;
                (size.powf(1.5) / (1.0 + 3.0 * share), size, laid)
            })
            .reduce(|best, next| if next.0 > best.0 { next } else { best })
            .unwrap_or_else(|| (0.0, roomy, lay(roomy)));

        // The first step waits below an empty row.
        let smaller = |k: usize, s: &Setting| set(&steps[k], s.size * 0.95);
        if let Some(first) = set_steps.first_mut() {
            while ROW_PITCH * size + side * height(first) > below(size) && first.size > 1.0 {
                *first = smaller(0, first);
            }
        }
        for k in 0..set_steps.len() {
            loop {
                let own = height(&set_steps[k]);
                let next = set_steps.get(k + 1).map_or(0.0, |s| side * height(s));
                let taller = if next > own { k + 1 } else { k };
                if own + next <= below(size) || set_steps[taller].size < 1.0 {
                    break;
                }
                set_steps[taller] = smaller(taller, &set_steps[taller]);
            }
        }

        let glides: Vec<f64> = (0..steps.len()).map(|k| glide_time(steps, k)).collect();
        let blocks = set_steps
            .iter()
            .enumerate()
            .map(|(k, set)| {
                let lines = words[steps[k].lines.clone()].iter().zip(&set.rows);
                Block {
                    lines: lines
                        .map(|(w, rows)| rows.iter().map(|r| w.text(r)).collect())
                        .collect(),
                    size: set.size,
                    height: height(set),
                    stays: above(set, size),
                    time: steps[k].time,
                    glide: glides[k],
                    marks: if highlight {
                        let rows = words[steps[k].lines.clone()].iter().zip(&set.rows);
                        let widths = rows.flat_map(|(w, rows)| rows.iter().map(|r| w.row_width(r)));
                        let share = set.size / MEASURE_SIZE / area.x;
                        marks(steps, k, widths.map(|w| f64::from(w * share)).collect())
                    } else {
                        Vec::new()
                    },
                    pens: pens(steps, k, &strokes[steps[k].lines.clone()]),
                }
            })
            .collect();
        Self {
            blocks,
            size,
            gap: LINE_GAP * size,
            anchor,
            highlight,
        }
    }

    /// The step being sung at `now`, or -1 before the first.
    fn current(&self, now: f64) -> isize {
        self.blocks.partition_point(|b| b.time <= now) as isize - 1
    }

    /// The step at the fixed height at `now`, with a fraction while the lines move up to it.
    fn position(&self, now: f64) -> f32 {
        let current = self.current(now);
        match usize::try_from(current) {
            Ok(k) => {
                let block = &self.blocks[k];
                current as f32 - 1.0 + ramp(now, block.time, block.glide)
            }
            Err(_) => -1.0,
        }
    }

    /// The steps around `position`, from the top down.
    fn place(&self, position: f32) -> Vec<Placed> {
        let base = position.floor() as isize;
        let block = |k: isize| usize::try_from(k).ok().and_then(|k| self.blocks.get(k));
        let scale = |k: isize| {
            if self.highlight {
                1.0
            } else {
                trio_scale(k as f32 - position)
            }
        };
        let height = |k: isize| match block(k) {
            Some(block) => block.height * scale(k),
            // An empty row stands in for a line before the first.
            None => ROW_PITCH * self.size * scale(k),
        };
        let step = height(base) + self.gap;
        let top = self.anchor - step * (position - base as f32);
        let tops = [
            top - self.gap - height(base - 1),
            top,
            top + step,
            top + step + height(base + 1) + self.gap,
        ];
        (base - 1..)
            .zip(tops)
            .filter_map(|(k, top)| {
                let placed = Placed {
                    step: usize::try_from(k).ok()?,
                    top,
                    distance: k as f32 - position,
                    scale: scale(k),
                    ink: flow_ink(k as f32 - position, block(k)?.stays),
                };
                (placed.ink > 0.0).then_some(placed)
            })
            .collect()
    }

    /// Whether anything changes at `now`, shown with `motion` or without. Without it the strokes
    /// of the highlighter appear whole and fade in with their step.
    fn moving(&self, now: f64, motion: bool) -> bool {
        self.blocks.iter().any(|b| {
            (b.time..b.time + b.glide.max(STILL_FADE)).contains(&now)
                || b.pens.iter().any(|p| p.moving(now, motion))
                || motion && b.marks.iter().any(|m| m.moving(now, motion))
        })
    }
}

/// Opacity of a step `distance` steps below the fixed height, negative above it. One that
/// doesn't have room above is gone when it gets there.
fn flow_ink(distance: f32, stays: bool) -> f32 {
    let sung = if stays { SUNG_ALPHA } else { 0.0 };
    match distance {
        d if d >= 2.0 => 0.0,
        d if d >= 0.0 => lerp(1.0, UPCOMING_ALPHA, d.min(1.0)),
        d if d >= -1.0 => lerp(1.0, sung, -d),
        d => lerp(sung, 0.0, (-d - 1.0).min(1.0)),
    }
}

/// Seconds the lines take to move up to step `k`.
fn glide_time(steps: &[Step], k: usize) -> f64 {
    let room = steps
        .get(k + 1)
        .map_or(f64::INFINITY, |next| next.time - steps[k].time);
    (room * GLIDE_SHARE).min(STACK_SCROLL)
}

/// When each line of step `k` is written: while the step before it is sung, from when it nears
/// its place, or during the intro. `strokes` holds the strokes of each.
fn pens(steps: &[Step], k: usize, strokes: &[f64]) -> Vec<Timing> {
    let sung = steps[k].time;
    let total: f64 = strokes.iter().sum();
    let easy = total / PEN_SPEED;
    let (mut at, seconds) = match k.checked_sub(1) {
        None => {
            let seconds = easy.min(sung * WRITING_SHARE);
            ((sung - FIRST_AHEAD - seconds).max(0.0), seconds)
        }
        Some(before) => {
            let from = steps[before].time;
            let room = sung - from;
            let wait = glide_time(steps, before) * PEN_WAIT;
            let seconds = easy.min(room * WRITING_SHARE - wait);
            let waits = steps[before].over < sung || room > LONG_LINE;
            let late = if waits {
                sung - GAP_AHEAD - seconds
            } else {
                f64::NEG_INFINITY
            };
            (late.max(from + wait), seconds)
        }
    };
    strokes
        .iter()
        .map(|s| {
            let pen = Timing::new(at, seconds * s / total.max(f64::EPSILON));
            at = pen.written;
            pen
        })
        .collect()
}

/// When the rows of step `k` are highlighted, one after another as it arrives, for rows of these
/// `widths` relative to the page's.
fn marks(steps: &[Step], k: usize, widths: Vec<f64>) -> Vec<Timing> {
    let glide = glide_time(steps, k);
    let mut at = steps[k].time + glide * PEN_WAIT;
    let room = steps
        .get(k + 1)
        .map_or(f64::INFINITY, |next| next.time - steps[k].time);
    let natural = |w: &f64| (MARK_TIME * w).max(MIN_MARK);
    let total: f64 = widths.iter().map(|w| natural(w) + MARK_LIFT).sum();
    let hurry = ((room * MARK_SHARE - glide * PEN_WAIT) / total).min(1.0);
    widths
        .iter()
        .map(|w| {
            let mark = Timing::new(at, natural(w) * hurry);
            at = mark.written + MARK_LIFT * hurry;
            mark
        })
        .collect()
}

/// Name of the slot with the [`MarkedRow`]s of the last frame.
const MARKED_ROWS: &str = "handwritten-marked-rows";

/// Paints the flow in `area` at opacity `alpha`. Without motion the lines take their next
/// places at once and fade in there.
fn paint_flow(painter: &Painter, area: Rect, unit: f32, view: &View, flow: &Flow, alpha: f32) {
    let now = view.player.elapsed().as_secs_f64();
    if flow.moving(now, view.motion) {
        keep_writing(painter, view);
    }
    let current = flow.current(now);
    let mut settled = 1.0;
    let position = if view.motion {
        flow.position(now)
    } else {
        if let Some(block) = usize::try_from(current).ok().map(|k| &flow.blocks[k]) {
            settled = ramp(now, block.time, block.glide.min(STILL_FADE));
        }
        current as f32
    };
    let ppp = painter.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let (left, page_top) = (snap(area.left()), area.top());
    let edge = flow.size * EDGE;
    let top_edge = (flow.size * TOP_EDGE).min(unit * PAGE_GAP * TOP_EDGE_SHARE);
    let marker = mark_colour(view);
    // Only the rows of this frame go back, so those that left the page are dropped.
    let slot = Id::unique(MARKED_ROWS);
    let taken = painter.ctx().data_mut(|d| d.remove_temp(slot));
    let mut rows_before: Vec<MarkedRow> = taken.unwrap_or_default();
    let mut rows_kept = Vec::new();
    for placed in flow.place(position) {
        let block = &flow.blocks[placed.step];
        let size = block.size;
        // The line being sung comes to rest on whole pixels.
        let rest = snap(page_top + flow.anchor);
        let top = rest + placed.top - flow.anchor;
        let mut y = 0.0;
        let mut marks = block.marks.iter().enumerate();
        // The highlighter is gone halfway up, so the writing soon has its own ink again.
        let marked = (1.0 + 2.0 * placed.distance).clamp(0.0, 1.0);
        for (line, pen) in block.lines.iter().zip(&block.pens) {
            let line_top = y;
            y += line_height(line.len()) * size;
            if now < pen.start {
                continue;
            }
            let rows: Vec<_> = line.iter().map(|r| lay_out(painter, r, size)).collect();
            let (progress, shown) = if view.motion {
                (pen.progress(now), 1.0)
            } else {
                (1.0, pen.still_fade(now).min(settled))
            };
            for (i, galley) in written_rows(&rows, progress, size).into_iter().enumerate() {
                let row = line_top + i as f32 * size * ROW_PITCH;
                let row_top = top + row * placed.scale;
                let row_bottom = row_top + size * ROW_PITCH * placed.scale;
                let clear = ((row_top - page_top) / top_edge + 1.0)
                    .min((area.bottom() - row_bottom) / edge)
                    .clamp(0.0, 1.0);
                let lift = (galley.size().y - size * ROW_PITCH) / 2.0;
                let down = snap(rest + row - lift) - rest;
                let pos = Pos2::new(left, top + down * placed.scale);
                let ink = placed.ink * clear * shown * alpha;
                let mark = marks.next().filter(|(_, m)| now >= m.start && marked > 0.0);
                if let Some((n, mark)) = mark {
                    let (drawn, fade) = if view.motion {
                        (mark.progress(now), marked)
                    } else {
                        (1.0, if placed.distance < 0.0 { 0.0 } else { settled })
                    };
                    let seed = (placed.step * 31 + n) as u32;
                    let stroke = Stroke::new(seed, galley.size().x / size, drawn);
                    let place = (placed.step, n);
                    let before = rows_before.iter().position(|r| r.place == place);
                    let before = before.map(|i| rows_before.swap_remove(i));
                    let row = MarkedRow::new(before, place, stroke, &galley, size, fade, 1.0 / ppp);
                    let origin = pos + Vec2::new(0.0, baseline(&galley));
                    painter.add(row.trace.mesh(origin, marker, fade * clear * alpha));
                    paint_scaled(painter, pos, Arc::clone(&row.inked), placed.scale, ink);
                    if drawn >= 1.0 {
                        rows_kept.push(row);
                    }
                    continue;
                }
                paint_scaled(painter, pos, galley, placed.scale, ink);
            }
        }
    }
    if !rows_kept.is_empty() {
        painter.ctx().data_mut(|d| d.insert_temp(slot, rows_kept));
    }
}

/// Paints a galley scaled from its top left at `pos`, which may lie between pixels. Its letters
/// keep their one size in the font texture, so they change smoothly.
fn paint_scaled(painter: &Painter, pos: Pos2, galley: Arc<Galley>, scale: f32, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let mut shape = TextShape::new(Pos2::ZERO, galley, INK).with_opacity_factor(alpha);
    if scale != 1.0 {
        shape.transform(TSTransform::from_scaling(scale));
    }
    // Text is painted from whole pixels, so the rest goes into the rows.
    let ppp = painter.pixels_per_point();
    let whole = (pos * ppp).round() / ppp;
    let rest = pos - whole;
    if rest != Vec2::ZERO {
        for row in &mut Arc::make_mut(&mut shape.galley).rows {
            row.pos += rest;
        }
    }
    shape.pos = whole;
    painter.add(shape);
}

/// Where and when synced lyrics are on the page; nothing for others.
#[derive(Clone, Copy, Default)]
struct OnPage {
    /// Baseline of the line being sung, also when no line rests there.
    level: Option<f32>,
    /// When the first line starts to be written, in seconds into the song.
    first: Option<f64>,
}

/// Paints the lyrics at opacity `alpha`.
fn paint_lyrics(
    painter: &Painter,
    sheet: &Sheet,
    unit: f32,
    view: &View,
    song: &SongInfo,
    alpha: f32,
) -> OnPage {
    let area = sheet.page;
    let lyrics = match &view.lyrics {
        LyricsState::Found(lyrics) => lyrics,
        LyricsState::Loading => {
            let size = unit * LYRICS_SIZE * 0.8;
            let pos = area.left_top();
            let galley = lay_out(painter, "Searching lyrics…", size);
            paint_row(painter, pos, galley, size, alpha * 0.4);
            return OnPage::default();
        }
        LyricsState::NotFound => return OnPage::default(),
    };
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return OnPage::default();
    }
    let largest = unit * LYRICS_SIZE * view.sizes.lyrics;
    let key = layout_key(painter, view, song, lyrics, area.size(), largest);
    if lyrics.is_synced() && view.lyrics_writing != LyricsWriting::Live {
        let highlight = view.lyrics_writing == LyricsWriting::Highlight;
        let flow = kept(painter, "handwritten-flow", key, || {
            let (steps, words, strokes) = measured(painter, lyrics);
            let size = area.size();
            Flow::new(&steps, &words, &strokes, size, largest, highlight)
        });
        paint_flow(painter, area, unit, view, &flow, alpha);
        let first = flow.blocks.first().and_then(|b| b.pens.first());
        return OnPage {
            level: Some(sung_baseline(painter, area, flow.anchor, flow.size)),
            first: first.map(|pen| pen.start),
        };
    }
    let book = kept(painter, "handwritten-book", key, || {
        let (steps, words, strokes) = measured(painter, lyrics);
        let synced = lyrics.is_synced();
        let mut book = Book::new(&steps, &words, area.size(), largest, synced);
        book.timings = if synced {
            live_timings(&steps, &book.pages, &strokes)
        } else {
            let duration = song.duration.map(|d| d.as_secs_f64());
            plain_timings(&book.pages, &strokes, duration)
        };
        book
    });
    let now = view.player.elapsed().as_secs_f64();
    if book.timings.iter().any(|t| t.moving(now, view.motion)) {
        keep_writing(painter, view);
    }

    for (i, time) in book.timings.iter().enumerate() {
        if time.strength(now) <= 0.0 {
            continue;
        }
        let (rows, size) = &book.rows[i];
        let rows: Vec<_> = rows.iter().map(|r| lay_out(painter, r, *size)).collect();
        let pos = Pos2::new(area.left(), area.top() + book.offsets[i]);
        paint_line(painter, pos, &rows, *size, view.motion, now, *time, alpha);
    }
    if !lyrics.is_synced() {
        return OnPage::default();
    }
    let anchor = anchor(largest, area.height());
    OnPage {
        level: Some(sung_baseline(painter, area, anchor, largest)),
        first: book.timings.first().map(|t| t.start),
    }
}

/// Identifies the song's lyrics laid out for an area of this size.
fn layout_key(
    painter: &Painter,
    view: &View,
    song: &SongInfo,
    lyrics: &Lyrics,
    area: Vec2,
    largest: f32,
) -> u64 {
    // The size of letters from the fallback font tells a change of display font.
    let fallback = lay_out(painter, "Ŋŋ漢", MEASURE_SIZE).size();
    let mut hasher = DefaultHasher::new();
    (&song.file, song.duration, view.lyrics_writing).hash(&mut hasher);
    [area.x, area.y, largest, fallback.x, fallback.y]
        .map(f32::to_bits)
        .hash(&mut hasher);
    hash_lyrics(lyrics, &mut hasher);
    hasher.finish()
}

pub(super) fn hash_lyrics(lyrics: &Lyrics, hasher: &mut DefaultHasher) {
    match lyrics {
        Lyrics::Synced(lines) => lines.iter().for_each(|l| (l.time, &l.text).hash(hasher)),
        Lyrics::Plain(lines) => lines.hash(hasher),
    }
}

/// What `make` returned for `key`, kept under `name` until the key changes.
pub(super) fn kept<T: Send + Sync + 'static>(
    painter: &Painter,
    name: &str,
    key: u64,
    make: impl FnOnce() -> T,
) -> Arc<T> {
    let slot = Id::unique(name);
    let found = painter.ctx().data(|d| d.get_temp::<(u64, Arc<T>)>(slot));
    if let Some((_, value)) = found.filter(|(k, _)| *k == key) {
        return value;
    }
    let value = Arc::new(make());
    painter
        .ctx()
        .data_mut(|d| d.insert_temp(slot, (key, Arc::clone(&value))));
    value
}

/// The steps of the lyrics, with each line measured and the strokes it takes.
fn measured(painter: &Painter, lyrics: &Lyrics) -> (Vec<Step>, Vec<Words>, Vec<f64>) {
    let (lines, steps) = match lyrics {
        Lyrics::Synced(lines) => read_steps(
            lines
                .iter()
                .map(|l| (Some(l.time.as_secs_f64()), l.text.as_str())),
        ),
        Lyrics::Plain(lines) => read_steps(lines.iter().map(|l| (None, l.as_str()))),
    };
    let words = lines.iter().map(|l| Words::measure(painter, l)).collect();
    let strokes = lines
        .iter()
        .map(|l| f64::from(strokes(&[lay_out(painter, l, MEASURE_SIZE)])))
        .collect();
    (steps, words, strokes)
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::config::TextSizes;
    use crate::player::PlayerState;
    use crate::ui::fonts::{BOOK, BOOK_ITALIC};
    use egui::epaint::ClippedShape;
    use encore::genius::Note;
    use std::time::Duration;

    /// Every character ten wide.
    fn words(text: &str) -> Words {
        Words::new(text, |t| t.chars().count() as f32 * 10.0)
    }

    fn rows(text: &str, width: f32) -> Vec<String> {
        let w = words(text);
        w.wrap(width).iter().map(|r| w.text(r)).collect()
    }

    #[test]
    fn wrapping_balances_rows() {
        assert_eq!(rows("one two", 100.0), ["one two"]);
        // Filling the first row would leave "five" alone.
        assert_eq!(
            rows("one two three four five", 190.0),
            ["one two three", "four five"]
        );
        assert_eq!(
            rows("Quiet nights and miles of rain", 130.0),
            ["Quiet nights", "and miles", "of rain"]
        );
        assert_eq!(rows("extraordinary day", 50.0), ["extraordinary", "day"]);
        assert!(rows("", 100.0).is_empty());
    }

    #[test]
    fn scripts_without_spaces_wrap_between_characters() {
        assert_eq!(rows("今夜、你可否", 30.0), ["今夜、", "你可否"]);
        assert_eq!(rows("don't stop", 60.0), ["don't", "stop"]);
    }

    #[test]
    fn steps_keep_stanzas_gaps_and_shared_times() {
        let source = [(1.0, "a"), (2.0, "b"), (2.0, "b2"), (4.0, " "), (9.0, "c")];
        let (lines, steps) = read_steps(source.iter().map(|(t, l)| (Some(*t), *l)));
        assert_eq!(lines, ["a", "b", "b2", "c"]);
        let seen: Vec<_> = steps
            .iter()
            .map(|s| (s.lines.clone(), s.time, s.over, s.opens))
            .collect();
        assert_eq!(
            seen,
            [
                (0..1, 1.0, 2.0, true),
                (1..3, 2.0, 4.0, false),
                (3..4, 9.0, f64::INFINITY, true)
            ]
        );
        let (_, steps) = read_steps(["", "a", "b", "", "c"].iter().map(|l| (None, *l)));
        let opens: Vec<bool> = steps.iter().map(|s| s.opens).collect();
        assert_eq!(opens, [true, false, true]);
    }

    fn page_lengths(heights: &[f32], stanzas: &[usize], room: f32) -> Vec<usize> {
        let mut opens = vec![false; heights.len()];
        stanzas.iter().for_each(|&i| opens[i] = true);
        let (pages, _) = paginate(heights, &opens, room, true);
        pages.iter().map(|p| p.len()).collect()
    }

    #[test]
    fn pages_follow_stanzas_and_stay_balanced() {
        assert_eq!(page_lengths(&[1.0; 8], &[0, 4], 9.0), [4, 4]);
        assert_eq!(page_lengths(&[1.0; 5], &[0], 9.0), [3, 2]);
        assert_eq!(page_lengths(&[1.0; 7], &[0, 3], 9.0), [3, 4]);
        // A stanza of one line joins another.
        assert_eq!(page_lengths(&[1.0; 4], &[0, 3], 9.0), [4]);
        assert_eq!(page_lengths(&[1.0; 6], &[0], 2.5), [2, 2, 2]);
    }

    #[test]
    fn pages_break_where_the_next_line_stays_above_the_last() {
        // A line of three rows needs three above the last one.
        let heights = [1.0, 1.0, 3.0, 1.0, 1.0, 1.0];
        let (pages, _) = paginate(&heights, &[false; 6], 9.0, true);
        for pair in pages.windows(2) {
            let above = heights[pair[0].start..pair[0].end - 1].iter().sum::<f32>();
            assert!(heights[pair[1].start] <= above, "{pages:?}");
        }
    }

    /// Steps, words and strokes of lines sung at these times, blank ones standing for gaps.
    fn read(source: &[(f64, &str)]) -> (Vec<Step>, Vec<Words>, Vec<f64>) {
        let (lines, steps) = read_steps(source.iter().map(|(t, l)| (Some(*t), *l)));
        let words = lines.iter().map(|l| words(l)).collect();
        let strokes = lines.iter().map(|l| l.chars().count() as f64).collect();
        (steps, words, strokes)
    }

    fn book_at(source: &[(f64, &str)], area: Vec2, largest: f32) -> (Vec<Step>, Book) {
        let (steps, words, strokes) = read(source);
        let mut book = Book::new(&steps, &words, area, largest, true);
        book.timings = live_timings(&steps, &book.pages, &strokes);
        (steps, book)
    }

    fn flow_at(source: &[(f64, &str)], area: Vec2, largest: f32) -> Flow {
        flow_with(source, area, largest, false)
    }

    fn flow_with(source: &[(f64, &str)], area: Vec2, largest: f32, highlight: bool) -> Flow {
        let (steps, words, strokes) = read(source);
        Flow::new(&steps, &words, &strokes, area, largest, highlight)
    }

    /// `count` short lines, `interval` seconds apart from 0:10 on.
    fn even_source(count: u32, interval: f64) -> Vec<(f64, &'static str)> {
        (0..count)
            .map(|i| (10.0 + interval * f64::from(i), "some words"))
            .collect()
    }

    const AREAS: [(Vec2, f32); 4] = [
        (Vec2::new(800.0, 640.0), 85.0),
        (Vec2::new(500.0, 420.0), 170.0),
        (Vec2::new(900.0, 1400.0), 85.0),
        (Vec2::new(300.0, 200.0), 60.0),
    ];

    /// Lines of varied lengths at varied paces, with gaps and shared times.
    fn varied_source(seed: u64) -> Vec<(f64, String)> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % n
        };
        let mut time = next(8) as f64;
        (0..40)
            .map(|_| {
                let words = 1 + next(4) * next(5);
                let text = match next(9) {
                    0 => String::new(),
                    _ => (0..words)
                        .map(|_| "w".repeat(1 + next(9) as usize) + " ")
                        .collect(),
                };
                let at = time;
                time += [0.0, 0.5, 0.5, 1.0, 2.0, 3.5, 6.0, 20.0][next(8) as usize];
                (at, text)
            })
            .collect()
    }

    #[test]
    fn pages_hold_their_lines_and_never_overlap() {
        for seed in 1..30 {
            let source = varied_source(seed);
            let source: Vec<(f64, &str)> = source.iter().map(|(t, l)| (*t, l.as_str())).collect();
            for (area, largest) in AREAS {
                let (_, book) = book_at(&source, area, largest);
                for ((rows, size), top) in book.rows.iter().zip(&book.offsets) {
                    let height = (line_height(rows.len()) - LINE_GAP) * size;
                    assert!(top + height <= area.y + 0.1);
                }
                for (rows, size) in &book.rows {
                    for row in rows {
                        let width = words(row).widest(&[0..words(row).words.len()]);
                        let reach = (width / MEASURE_SIZE + OVERHANG) * size;
                        assert!(reach <= area.x + 0.1, "{reach} of {}", area.x);
                    }
                }
                let end = source.last().map_or(0.0, |s| s.0) + 5.0;
                for now in (0..(end * 12.0) as usize).map(|i| i as f64 / 12.0) {
                    let mut seen: Vec<(f32, f32)> = (0..book.rows.len())
                        .filter(|&i| book.timings[i].strength(now) > 0.0)
                        .map(|i| {
                            let (rows, size) = &book.rows[i];
                            let top = book.offsets[i];
                            (top, top + line_height(rows.len()) * size)
                        })
                        .collect();
                    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
                    assert!(
                        seen.windows(2).all(|w| w[0].1 <= w[1].0 + 0.1),
                        "{seed} at {now}: {seen:?}"
                    );
                }
            }
        }
    }

    /// Runs `check` on the flow of varied lyrics in windows of several shapes.
    fn each_flow(check: impl Fn(&Flow, Vec2, f64)) {
        for seed in 1..30 {
            let source = varied_source(seed);
            let source: Vec<(f64, &str)> = source.iter().map(|(t, l)| (*t, l.as_str())).collect();
            let end = source[source.len() - 1].0 + 5.0;
            for (area, largest) in AREAS {
                for highlight in [false, true] {
                    check(&flow_with(&source, area, largest, highlight), area, end);
                }
            }
        }
    }

    #[test]
    fn every_line_is_written_before_it_is_sung() {
        each_flow(|flow, _, _| {
            for (k, block) in flow.blocks.iter().enumerate() {
                for pen in &block.pens {
                    assert!(pen.start <= pen.written && pen.written <= block.time);
                }
                if k > 0 {
                    let before = flow.blocks[k - 1].time;
                    assert!(block.pens[0].start >= before);
                }
            }
        });
    }

    #[test]
    fn lines_in_the_flow_never_overlap() {
        each_flow(|flow, area, end| {
            for now in (0..(end * 12.0) as usize).map(|i| i as f64 / 12.0) {
                let placed = flow.place(flow.position(now));
                let bottom = |p: &Placed| p.top + flow.blocks[p.step].height * p.scale;
                for pair in placed.windows(2) {
                    assert!(bottom(&pair[0]) + flow.gap * 0.99 <= pair[1].top);
                }
                let current = flow.current(now);
                let settled = usize::try_from(current)
                    .is_ok_and(|k| now >= flow.blocks[k].time + flow.blocks[k].glide);
                if settled || current < 0 {
                    assert!(placed.len() <= 3);
                    let last = placed.last().map_or(0.0, bottom);
                    // Clear of the edge the lines dissolve at.
                    assert!(
                        last <= area.y - EDGE * flow.size + 0.1,
                        "{last} {area} {} {placed:?} {current}",
                        flow.size
                    );
                    assert!(placed.iter().all(|p| p.top >= -0.1));
                }
            }
        });
    }

    #[test]
    fn the_line_being_sung_stays_in_place() {
        let mut anchors = Vec::new();
        for seed in 1..30 {
            let source = varied_source(seed);
            let source: Vec<(f64, &str)> = source.iter().map(|(t, l)| (*t, l.as_str())).collect();
            let flow = flow_at(&source, AREAS[0].0, AREAS[0].1);
            for (k, block) in flow.blocks.iter().enumerate() {
                let end = flow.blocks.get(k + 1).map_or(1e9, |b| b.time) - 1e-3;
                for now in [block.time + block.glide, end] {
                    let placed = flow.place(flow.position(now));
                    let sung = placed.iter().find(|p| p.step == k).expect("current line");
                    assert_eq!((sung.scale, sung.ink), (1.0, 1.0));
                    anchors.push(sung.top);
                    for side in placed.iter().filter(|p| p.step != k) {
                        assert_eq!(side.scale, SIDE_SCALE);
                    }
                }
            }
        }
        assert!(anchors.iter().all(|a| *a == anchors[0]));
    }

    #[test]
    fn highlighted_lines_keep_their_size() {
        let flow = flow_with(&even_source(6, 3.0), AREAS[0].0, AREAS[0].1, true);
        for now in (0..300).map(|i| f64::from(i) * 0.1) {
            let placed = flow.place(flow.position(now));
            assert!(placed.iter().all(|p| p.scale == 1.0));
        }
        let plain = flow_at(&even_source(6, 3.0), AREAS[0].0, AREAS[0].1);
        assert_eq!(flow.anchor, plain.anchor);
    }

    #[test]
    fn strokes_are_drawn_early_in_a_lines_time() {
        each_flow(|flow, _, _| {
            for (k, block) in flow.blocks.iter().enumerate() {
                let rows = block.lines.iter().map(Vec::len).sum();
                assert_eq!(block.marks.len(), if flow.highlight { rows } else { 0 });
                let next = flow.blocks.get(k + 1).map_or(f64::INFINITY, |b| b.time);
                for mark in &block.marks {
                    assert!(mark.start >= block.time && mark.written > mark.start);
                    let end = block.time + (next - block.time) * MARK_SHARE;
                    assert!(mark.written <= end + 1e-6);
                    assert!(mark.written - mark.start <= MARK_TIME + 1e-6);
                }
                assert!(block.marks.windows(2).all(|m| m[0].written <= m[1].start));
            }
        });
    }

    #[test]
    fn strokes_keep_to_their_row() {
        for seed in 0..300 {
            let whole = Stroke::new(seed, 9.0, 1.0);
            for i in 0..=100 {
                let t = i as f32 / 100.0;
                let [top, bottom] = whole.edges(lerp(-0.2, 9.2, t));
                // Clear of the stroke on the row above, and of the next line.
                assert!(top > MARK_BELOW + 0.05 - ROW_PITCH && bottom < LINE_GAP * 0.6);
                assert!(bottom - top < ROW_PITCH);
                let [left, right] = whole.ends(t);
                // Inside the room lines keep for letters that reach far.
                assert!(left > -OVERHANG && right < 9.0 + OVERHANG - 0.05);
            }
            assert_eq!(whole.cover(Vec2::new(4.0, -0.2)), 1.0);
            assert_eq!(whole.cover(Vec2::new(4.0, 0.5)), 0.0);
            let half = Stroke::new(seed, 9.0, 0.3);
            assert_eq!(half.cover(Vec2::new(0.5, -0.2)), 1.0);
            assert_eq!(half.cover(Vec2::new(8.0, -0.2)), 0.0);
            let [start, _] = [Stroke::new(seed, 9.0, 0.0), whole];
            assert_eq!(start.cover(Vec2::new(0.5, -0.2)), 0.0);
        }
    }

    /// Everything that decides how shapes look, to the bit: opacities, places and vertices.
    fn to_the_bit(shapes: &[ClippedShape]) -> Vec<Vec<u32>> {
        let vertices = |mesh: &Mesh| {
            let bits = |v: &Vertex| {
                let at = [v.pos.x, v.pos.y, v.uv.x, v.uv.y].map(f32::to_bits);
                [
                    at[0],
                    at[1],
                    at[2],
                    at[3],
                    u32::from_ne_bytes(v.color.to_array()),
                ]
            };
            let points = mesh.vertices.iter().flat_map(bits);
            points
                .chain(mesh.indices.iter().copied())
                .collect::<Vec<_>>()
        };
        let all = shapes.iter().map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) => vertices(mesh),
            egui::Shape::Text(text) => {
                let place = [text.opacity_factor, text.pos.x, text.pos.y];
                let mut bits = place.map(f32::to_bits).to_vec();
                for PlacedRow { pos, row, .. } in &text.galley.rows {
                    bits.extend([pos.x, pos.y].map(f32::to_bits));
                    bits.extend(vertices(&row.visuals.mesh));
                }
                bits
            }
            other => panic!("{other:?} in the flow"),
        });
        all.collect()
    }

    /// A flow of highlighted lines drawn by itself.
    struct FlowPage {
        ctx: egui::Context,
        flow: Flow,
        area: Rect,
        alpha: f32,
        motion: bool,
        /// Pixels per point, and the side of the font atlas.
        ppp: f32,
        atlas: usize,
    }

    impl FlowPage {
        fn new(source: &str, motion: bool) -> Self {
            let area = Rect::from_min_size(Pos2::new(61.3, 140.7), Vec2::new(800.0, 640.0));
            let mut page = Self {
                ctx: with_fonts(),
                flow: flow_at(&[], area.size(), 85.0),
                area,
                alpha: 1.0,
                motion,
                ppp: 1.0,
                atlas: 4096,
            };
            page.set(source, 85.0);
            page
        }

        /// Shows the lines of `source` at `largest` at the most.
        fn set(&mut self, source: &str, largest: f32) {
            let lyrics = encore::lyrics::lrc::parse_lrc(source);
            let size = self.area.size();
            let mut flow = None;
            self.run(|painter| {
                let (steps, words, strokes) = measured(painter, &lyrics);
                flow = Some(Flow::new(&steps, &words, &strokes, size, largest, true));
            });
            self.flow = flow.expect("a flow");
        }

        /// Runs a frame; returns its shapes and whether it asks for the next one at once.
        fn run(&self, mut paint: impl FnMut(&Painter)) -> (Vec<ClippedShape>, bool) {
            let viewport = egui::ViewportInfo {
                native_pixels_per_point: Some(self.ppp),
                ..Default::default()
            };
            let input = egui::RawInput {
                viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WIDE)),
                max_texture_side: Some(self.atlas),
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| paint(ui.painter()));
            output.textures_delta.clear();
            let root = &output.viewport_output[&egui::ViewportId::ROOT];
            (output.shapes, root.repaint_delay.is_zero())
        }

        fn frame(&self, now: f64, state: PlayState) -> (Vec<ClippedShape>, bool) {
            let mut player = player_at(now, None);
            player.state = state;
            let view = View {
                motion: self.motion,
                lyrics_writing: LyricsWriting::Highlight,
                ..test_view(&player)
            };
            self.run(|p| paint_flow(p, self.area, 1080.0, &view, &self.flow, self.alpha))
        }

        fn draw(&self, now: f64) -> Vec<ClippedShape> {
            self.frame(now, PlayState::Paused).0
        }

        /// The same with nothing kept from the frame before.
        fn draw_anew(&self, now: f64) -> Vec<ClippedShape> {
            let slot = Id::unique(MARKED_ROWS);
            self.ctx.data_mut(|d| d.remove_temp::<Vec<MarkedRow>>(slot));
            self.draw(now)
        }

        fn asks(&self, now: f64) -> bool {
            // What the frame before asked for is answered first.
            (0..3).fold(false, |_, _| self.frame(now, PlayState::Playing).1)
        }

        fn kept(&self) -> Vec<MarkedRow> {
            let slot = Id::unique(MARKED_ROWS);
            self.ctx.data(|d| d.get_temp(slot)).unwrap_or_default()
        }

        fn places(&self) -> Vec<(usize, usize)> {
            self.kept().iter().map(|r| r.place).collect()
        }
    }

    /// Steps of one row, of several, and of two lines, some close together and the last one after
    /// a gap.
    const MARKED: &str = "[00:04.00]Oh\n\
        [00:08.00]Paper boats are drifting under the old stone bridge tonight, my friend\n\
        [00:12.00]Harbour bells\n[00:12.00]Ringing low\n[00:13.20]Hey\n[00:14.10]Now\n\
        [00:15.00]\n[00:20.00]Nobody rows here any more\n";

    #[test]
    fn kept_rows_look_as_if_drawn_anew() {
        let other = MARKED
            .replace("Oh", "Ay")
            .replace("Harbour bells", "Quartz lamps");
        for motion in [true, false] {
            let mut page = FlowPage::new(MARKED, motion);
            // Each frame draws from what the one before it left.
            let check = |page: &FlowPage, now: f64| {
                let drawn = to_the_bit(&page.draw(now));
                assert!(drawn == to_the_bit(&page.draw_anew(now)), "at {now}");
            };
            for i in 0..=700 {
                check(&page, 3.5 + f64::from(i) / 60.0);
            }
            for now in [6.0, 10.0, 12.9] {
                check(&page, now);
                page.alpha = 0.37;
                check(&page, now);
                page.area = page.area.translate(Vec2::new(17.4, 5.9));
                check(&page, now);
                page.alpha = 1.0;
                for size in [40.0, 40.3, 85.0] {
                    page.set(MARKED, size);
                    check(&page, now);
                }
                page.set(&other, 85.0);
                check(&page, now);
                page.set(MARKED, 85.0);
                for ppp in [1.5, 1.0] {
                    page.ppp = ppp;
                    check(&page, now);
                }
            }
        }
    }

    #[test]
    fn kept_rows_stay_as_they_are_while_they_move() {
        let page = FlowPage::new(MARKED, true);
        let block = &page.flow.blocks[0];
        assert!(block.marks[0].written < block.time + block.glide - 0.05);
        page.draw(block.marks[0].written);
        let [row] = page.kept().try_into().ok().expect("one row");
        let look = |galley: &Galley| {
            let vertices = galley
                .rows
                .iter()
                .map(|r| (r.pos, r.row.visuals.mesh.clone()));
            vertices.collect::<Vec<_>>()
        };
        let before = look(&row.inked);
        let mut between_pixels = 0;
        for i in 1..=5 {
            let shapes = page.draw(block.marks[0].written + 0.02 * f64::from(i));
            let text = shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            });
            let moved = text.expect("the row").galley.rows[0].pos != row.plain.rows[0].pos;
            between_pixels += u32::from(moved);
            let [kept] = page.kept().try_into().ok().expect("one row");
            assert!(Arc::ptr_eq(&kept.inked, &row.inked) && Arc::ptr_eq(&kept.plain, &row.plain));
            assert!(look(&kept.inked) == before);
        }
        assert!(between_pixels > 0);

        // Neither a place between pixels nor a scale reaches the galley that was handed in.
        for (x, scale) in [(10.0, 1.0), (10.3, 1.0), (10.0, 0.7), (10.3, 0.7)] {
            page.run(|painter| {
                let pos = Pos2::new(x, 20.0);
                paint_scaled(painter, pos, Arc::clone(&row.inked), scale, 1.0);
            });
            assert!(look(&row.inked) == before, "at {x}, scaled by {scale}");
        }
    }

    #[test]
    fn a_marked_row_keeps_only_what_its_inputs_leave_right() {
        let ctx = with_fonts();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let look = |row: &MarkedRow| {
                let ink = row.trace.mesh(Pos2::new(3.3, 7.1), INK, 0.6);
                let letters = row.inked.rows[0].visuals.mesh.clone();
                (ink.vertices, ink.indices, letters)
            };
            let other = lay_out(ui.painter(), "Something else", 20.0);
            for (seed, text, size) in [
                (0, "Oh", 85.0),
                (32, "Paper boats are drifting", 61.7),
                (4711, "jolly", 23.0),
            ] {
                let galley = lay_out(ui.painter(), text, size);
                let stroke = Stroke::new(seed, galley.size().x / size, 1.0);
                let new = |before, stroke, galley: &Arc<Galley>, size, fade, pixel| {
                    MarkedRow::new(before, (1, 0), stroke, galley, size, fade, pixel)
                };
                let row = new(None, stroke, &galley, size, 0.5, 1.0);
                let same_text = Arc::new(Galley::clone(&galley));
                let next = Stroke::new(seed + 1, galley.size().x / size, 1.0);
                let wider = Stroke::new(seed, galley.size().x / size + 0.1, 1.0);
                // With whether the stroke and the letters are still right.
                let cases = [
                    ("nothing", stroke, &galley, size, 0.5, 1.0, [true, true]),
                    ("galley", stroke, &same_text, size, 0.5, 1.0, [true, false]),
                    ("fade", stroke, &galley, size, 0.4, 1.0, [true, false]),
                    ("pixel", stroke, &galley, size, 0.5, 2.0, [false, true]),
                    ("seed", next, &galley, size, 0.5, 1.0, [false, false]),
                    ("width", wider, &galley, size, 0.5, 1.0, [false, false]),
                    (
                        "size",
                        stroke,
                        &galley,
                        size + 0.5,
                        0.5,
                        1.0,
                        [false, false],
                    ),
                ];
                for (changed, stroke, galley, size, fade, pixel, right) in cases {
                    let anew = new(None, stroke, galley, size, fade, pixel);
                    let now = new(Some(row.clone()), stroke, galley, size, fade, pixel);
                    assert!(look(&now) == look(&anew), "{changed}");
                    // Parts that belong to no row show up where they are taken over.
                    let mut marked = row.clone();
                    marked.trace.points.clear();
                    marked.inked = Arc::clone(&other);
                    let now = new(Some(marked), stroke, galley, size, fade, pixel);
                    let taken = [now.trace.points.is_empty(), Arc::ptr_eq(&now.inked, &other)];
                    assert_eq!(taken, right, "{changed}");
                    // The next frame compares with the inputs of this one.
                    assert!(Arc::ptr_eq(&now.plain, galley));
                    let inputs = (now.stroke, now.size, now.fade, now.pixel);
                    assert_eq!(inputs, (stroke, size, fade, pixel));
                }
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn rows_are_kept_from_the_end_of_their_stroke_until_they_leave() {
        let page = FlowPage::new(MARKED, true);
        let (first, second) = (&page.flow.blocks[0], &page.flow.blocks[1]);
        let rows = second.marks.len();
        assert!(rows > 1);
        let of_second: Vec<_> = (0..rows).map(|n| (1, n)).collect();
        let check = |now: f64, expected: &[(usize, usize)]| {
            page.draw(now);
            assert_eq!(page.places(), expected, "at {now}");
        };
        check(3.0, &[]);
        check(first.marks[0].written - 0.01, &[]);
        check(first.marks[0].written, &[(0, 0)]);
        check(7.0, &[(0, 0)]);
        // The first line moves up and its highlighter fades.
        check(second.time + 0.05, &[(0, 0)]);
        check(second.time + second.glide, &[]);
        check(second.marks[0].written, &of_second[..1]);
        check(11.0, &of_second);
        // A jump to where no row is marked, to one where others are, and past them.
        check(3.0, &[]);
        check(11.0, &of_second);
        check(12.9, &[(2, 0), (2, 1)]);
        check(60.0, &[(5, 0)]);
        assert!(page
            .ctx
            .data(|d| d.get_temp::<Vec<MarkedRow>>(Id::unique(MARKED_ROWS)))
            .is_some());
        check(0.0, &[]);

        let still = FlowPage::new(MARKED, false);
        still.draw(11.0);
        assert_eq!(still.places(), of_second);
        still.draw(3.0);
        assert_eq!(still.places(), []);
    }

    #[test]
    fn letters_follow_the_font_atlas_when_it_is_emptied() {
        let mut page = FlowPage::new(MARKED, true);
        // Each letter's place in the atlas.
        let texture = |galley: &Galley| -> Vec<Pos2> {
            let mesh = &galley.rows[0].visuals.mesh;
            let first = mesh.vertices.iter().map(|v| v.uv);
            first.collect()
        };
        page.draw(6.0);
        let [before] = page.kept().try_into().ok().expect("one row");
        page.atlas -= 64;
        let drawn = to_the_bit(&page.draw(6.0));
        let [after] = page.kept().try_into().ok().expect("one row");
        assert!(!Arc::ptr_eq(&before.plain, &after.plain));
        assert!(texture(&before.plain) != texture(&after.plain));
        assert!(texture(&before.inked) != texture(&after.inked));
        assert!(drawn == to_the_bit(&page.draw_anew(6.0)));
        // The stroke has no letters.
        assert!(before.trace.points == after.trace.points);
    }

    #[test]
    fn without_motion_frames_are_asked_for_while_something_fades_only() {
        const FRAME: f64 = 1.0 / 60.0;
        let mut page = FlowPage::new(MARKED, false);
        let blocks = page.flow.blocks.clone();
        let step = |now: f64| {
            let window = |b: &Block| (b.time..b.time + b.glide.max(STILL_FADE)).contains(&now);
            blocks.iter().any(window)
        };
        let within = |times: &[Timing], now: f64, longest: f64| {
            let window = |t: &Timing| t.start..t.start + (t.written - t.start).min(longest);
            times.iter().any(|t| window(t).contains(&now))
        };
        let (mut only_moving, mut after_marks) = (0, 0);
        for i in 0..1260 {
            let now = f64::from(i) * FRAME;
            let any = |longest: f64, marks: bool| {
                step(now)
                    || blocks.iter().any(|b| {
                        within(&b.pens, now, longest) || marks && within(&b.marks, now, longest)
                    })
            };
            let (moving, still) = (any(f64::INFINITY, true), any(STILL_FADE, false));
            assert_eq!(page.flow.moving(now, true), moving, "at {now}");
            assert_eq!(page.flow.moving(now, false), still, "still at {now}");
            only_moving += u32::from(moving && !still);
            after_marks += u32::from(!still && blocks.iter().any(|b| within(&b.marks, now, 9.0)));
        }
        assert!(
            only_moving > 60 && after_marks > 10,
            "{only_moving} {after_marks}"
        );

        // The last line takes longer to write than to fade in.
        let pen = blocks[5].pens[0];
        assert!(pen.written - pen.start > 3.0 * STILL_FADE);
        for (now, moving, still) in [
            (pen.start - 0.05, false, false),
            (pen.start + 0.05, true, true),
            (pen.start + STILL_FADE - 0.02, true, true),
            (pen.start + STILL_FADE + 0.02, true, false),
            (pen.written - 0.05, true, false),
            (pen.written + 0.05, false, false),
        ] {
            page.motion = true;
            assert_eq!(page.asks(now), moving, "at {now}");
            page.motion = false;
            assert_eq!(page.asks(now), still, "still at {now}");
        }

        // Whatever changes has asked for its frame, but for the start of a change.
        let mut before = (to_the_bit(&page.draw(0.0)), false);
        for i in 1..1260 {
            let now = f64::from(i) * FRAME;
            let drawn = (to_the_bit(&page.draw(now)), page.flow.moving(now, false));
            let mut marks = blocks.iter().flat_map(|b| &b.marks);
            let is_marked = marks.any(|m| m.start > now - FRAME - 1e-9 && m.start <= now + 1e-9);
            if drawn.0 != before.0 {
                assert!(before.1 || drawn.1 || is_marked, "at {now}");
            }
            before = drawn;
        }
    }

    #[test]
    fn fading_and_clearing_lines_are_moving_with_and_without_motion() {
        let line = Timing {
            over: 10.0,
            leaves: 20.0,
            ..Timing::new(5.0, 2.0)
        };
        for (now, moving, still) in [
            (4.99, false, false),
            (5.0, true, true),
            (5.0 + STILL_FADE - 0.01, true, true),
            (5.0 + STILL_FADE + 0.01, true, false),
            (6.99, true, false),
            (7.01, false, false),
            (9.99, false, false),
            (10.0, true, true),
            (10.0 + FADE - 0.01, true, true),
            (10.0 + FADE + 0.01, false, false),
            (20.0, true, true),
            (20.0 + CLEAR - 0.01, true, true),
            (20.0 + CLEAR + 0.01, false, false),
        ] {
            assert_eq!(line.moving(now, true), moving, "at {now}");
            assert_eq!(line.moving(now, false), still, "still at {now}");
        }
        // A line written faster than that fades in as fast as it is written.
        let fast = Timing::new(5.0, 0.1);
        for motion in [true, false] {
            assert!(fast.moving(5.09, motion) && !fast.moving(5.11, motion));
        }
        assert_eq!((fast.still_fade(5.0), fast.still_fade(5.11)), (0.0, 1.0));
    }

    #[test]
    fn pages_of_lines_ask_for_frames_as_they_change() {
        let source = "[00:03.00]Lanterns drifting over the water\n[00:08.00]Harbour bells\n\
            [00:13.00]Paper boats\n[00:18.00]Nobody\n[00:23.00]Morning\n[00:28.00]Island\n";
        let synced = encore::lyrics::lrc::parse_lrc(source);
        let plain = Lyrics::Plain(source.lines().map(|l| l[10..].to_owned()).collect());
        for (lyrics, first) in [(synced, 3.0 - LIVE_LEAD), (plain, 0.0)] {
            let ctx = with_fonts();
            let asks = |now: f64, motion: bool| {
                let mut player = player_at(now, Some(40.0));
                player.state = PlayState::Playing;
                let view = View {
                    lyrics: LyricsState::Found(Arc::new(lyrics.clone())),
                    lyrics_writing: LyricsWriting::Live,
                    motion,
                    show_clock: false,
                    ..test_view(&player)
                };
                // Long enough for everything that follows the clock to settle.
                let time = ctx.input(|i| i.time);
                (1..=3).fold(false, |_, i| {
                    drawn_and_asks(&ctx, time + f64::from(i), &view).1
                })
            };
            for motion in [true, false] {
                assert!(asks(first + 0.1, motion), "{motion}");
                assert_eq!(asks(first + 0.6, motion), motion);
            }
            if lyrics.is_synced() {
                // The first line fades as the second one starts, which is written longer than
                // it takes to fade in.
                let second = 8.0 - LIVE_LEAD;
                assert!(asks(second + STILL_FADE + 0.05, false));
                assert!(!asks(second + 0.6, false));
            }
        }
    }

    #[test]
    fn a_still_title_page_asks_for_frames_while_the_title_and_the_artist_fade_in() {
        let title = "Lanterns Drifting";
        let ctx = with_fonts();
        let mut seconds = [0.0; 2];
        let mut output = ctx.run_ui(Default::default(), |ui| {
            seconds = [title, "Artist"]
                .map(|text| f64::from(strokes(&[lay_out(ui.painter(), text, 150.0)])) / PEN_SPEED);
        });
        output.textures_delta.clear();
        let artist = seconds[0] + TITLE_REST;
        let end = artist + seconds[1];
        assert!(seconds.iter().all(|s| *s > 2.0 * STILL_FADE));
        let asks = |now: f64, state: PlayState, motion: bool| {
            let mut player = titled(title, "Artist", now);
            player.state = state;
            let view = View {
                lyrics: LyricsState::NotFound,
                motion,
                ..test_view(&player)
            };
            let time = ctx.input(|i| i.time);
            (1..=3).fold(false, |_, i| {
                drawn_and_asks(&ctx, time + f64::from(i), &view).1
            })
        };
        for (now, moving, still) in [
            (0.0, true, true),
            (STILL_FADE - 0.05, true, true),
            (STILL_FADE + 0.05, true, false),
            (seconds[0] - 0.05, true, false),
            (seconds[0] + 0.1, true, false),
            (artist - 0.05, true, false),
            (artist + 0.05, true, true),
            (artist + STILL_FADE - 0.05, true, true),
            (artist + STILL_FADE + 0.05, true, false),
            (end - 0.05, true, false),
            (end + 0.05, false, false),
        ] {
            assert_eq!(asks(now, PlayState::Playing, true), moving, "at {now}");
            assert_eq!(
                asks(now, PlayState::Playing, false),
                still,
                "still at {now}"
            );
            assert!(!asks(now, PlayState::Paused, false), "paused at {now}");
        }
    }

    #[test]
    fn writing_on_the_highlighter_is_readable() {
        let check = |average: Color32, palette: &[Color32]| {
            let page = paper(average, most_vivid(palette));
            let mark = marker(Some(palette));
            for alpha in [MARK_ALPHA - 0.03, MARK_DENSE] {
                let seen = mix(mark, page, alpha);
                assert!(contrast(MARKED_INK, seen) >= 4.5, "{seen:?}");
                assert!(contrast(page, seen) >= 2.0, "{page:?} {seen:?}");
            }
        };
        for hue in (0..360).step_by(15) {
            for saturation in [0.0, 0.2, 0.6, 1.0] {
                for lightness in [0.05, 0.3, 0.5, 0.8] {
                    let c = from_hsl([hue as f32, saturation, lightness]);
                    let other = from_hsl([hue as f32 + 150.0, 0.7, 0.5]);
                    check(c, &[c]);
                    check(c, &[c, other]);
                }
            }
        }
        check(Color32::GRAY, &[]);
        assert_eq!(marker(None), from_hsl(PLAIN_MARK));
        assert_eq!(marker(Some(&[Color32::GRAY])), from_hsl(PLAIN_MARK));
    }

    #[test]
    fn lines_move_up_without_jumps() {
        let flow = flow_at(&even_source(4, 3.0), AREAS[0].0, AREAS[0].1);
        let at = |now: f64| flow.place(flow.position(now));
        let time = flow.blocks[1].time;
        let mut before = at(time);
        for i in 1..=400 {
            let after = at(time + STACK_SCROLL * f64::from(i) / 400.0);
            for a in &after {
                if let Some(b) = before.iter().find(|b| b.step == a.step) {
                    assert!(a.top <= b.top + 1e-3 && b.top - a.top < 3.0, "{b:?} {a:?}");
                    assert!((a.scale - b.scale).abs() < 0.01 && (a.ink - b.ink).abs() < 0.03);
                }
            }
            before = after;
        }
        assert_eq!(flow.position(time + STACK_SCROLL), 1.0);
    }

    #[test]
    fn live_lines_are_written_as_they_are_sung() {
        for gap in [0.5, 3.0] {
            let source = even_source(8, gap);
            let (steps, book) = book_at(&source, Vec2::new(800.0, 740.0), 85.0);
            let t = &book.timings;
            for i in 0..7 {
                assert!((t[i].start - (steps[i].time - LIVE_LEAD)).abs() < 1e-6);
                assert!(t[i].written < t[i + 1].start && t[i].written <= t[i].leaves);
                // Nothing of a line shows before its time, and it stays bright while sung.
                assert_eq!(t[i + 1].strength(t[i].written), 0.0);
                assert_eq!(t[i].strength(t[i].written), 1.0);
            }
            assert_eq!(book.pages[0], 0..4);
            assert_eq!([1, 2].map(|i| t[i].strength(t[3].written)), [SUNG_ALPHA; 2]);
            assert!((0..4).all(|i| t[i].strength(t[4].start) < 1e-3));
        }
    }

    #[test]
    fn half_second_lines_are_written_in_time() {
        let flow = flow_at(&even_source(12, 0.5), AREAS[0].0, AREAS[0].1);
        for (k, block) in flow.blocks.iter().enumerate() {
            let settled = block.time + block.glide;
            assert_eq!(flow.position(settled), k as f32);
            let next = flow.blocks.get(k + 1).map_or(f64::INFINITY, |b| b.time);
            assert!(settled <= next - 0.25);
            assert!(block.pens[0].written <= block.time - 0.5 * (1.0 - WRITING_SHARE) + 1e-6);
        }
    }

    #[test]
    fn ink_shows_what_is_sung_and_what_comes() {
        let flow = flow_at(&even_source(8, 3.0), AREAS[0].0, AREAS[0].1);
        let seen = |now: f64| -> Vec<(usize, f32)> {
            let placed = flow.place(flow.position(now)).into_iter();
            placed
                .filter(|p| now >= flow.blocks[p.step].pens[0].start)
                .map(|p| (p.step, p.ink))
                .collect()
        };
        assert_eq!(seen(5.0), []);
        assert_eq!(seen(9.5), [(0, UPCOMING_ALPHA)]);
        assert_eq!(seen(12.5), [(0, 1.0), (1, UPCOMING_ALPHA)]);
        for i in 1..7 {
            let now = 12.5 + 3.0 * i as f64;
            let expected = [(i - 1, SUNG_ALPHA), (i, 1.0), (i + 1, UPCOMING_ALPHA)];
            assert_eq!(seen(now), expected);
        }
        assert_eq!(seen(300.0), [(6, SUNG_ALPHA), (7, 1.0)]);
        // A line with no room above is gone by then.
        assert_eq!(
            (flow_ink(-1.0, true), flow_ink(-1.0, false)),
            (SUNG_ALPHA, 0.0)
        );
        const { assert!(UPCOMING_ALPHA > 1.5 * SUNG_ALPHA) };
    }

    #[test]
    fn lines_after_gaps_wait_for_their_time() {
        let source = [
            (20.0, "first line"),
            (24.0, ""),
            (60.0, "second line"),
            (90.0, "third"),
        ];
        let written = |flow: &Flow, k: usize| flow.blocks[k].pens[0].written;
        let flow = flow_at(&source, AREAS[0].0, AREAS[0].1);
        assert!((written(&flow, 0) - (20.0 - FIRST_AHEAD)).abs() < 1e-6);
        assert!((written(&flow, 1) - (60.0 - GAP_AHEAD)).abs() < 1e-6);
        assert!((written(&flow, 2) - (90.0 - GAP_AHEAD)).abs() < 1e-6);
        // The line before the gap stays in place through it.
        assert_eq!(flow.position(50.0), 0.0);
        // A song that starts at once shows its first line whole.
        let at_once = source.map(|(t, l)| (t - 20.0, l));
        let flow = flow_at(&at_once, AREAS[0].0, AREAS[0].1);
        assert_eq!(flow.blocks[0].pens[0].progress(0.0), 1.0);
    }

    #[test]
    fn lines_sharing_a_time_are_one_step() {
        let source = [
            (5.0, "a"),
            (10.0, "line"),
            (10.0, "translation"),
            (14.0, "b"),
        ];
        let flow = flow_at(&source, AREAS[0].0, AREAS[0].1);
        assert_eq!(flow.blocks.len(), 3);
        let pens = &flow.blocks[1].pens;
        assert!(pens[0].written <= pens[1].start + 1e-9 && pens[1].written < 10.0);
    }

    #[test]
    fn short_lines_are_written_at_the_largest_size() {
        let source = [(1.0, "one two"), (2.0, "three")];
        let (_, book) = book_at(&source, Vec2::new(1600.0, 700.0), 80.0);
        assert!(book.rows.iter().all(|(_, size)| *size == 80.0));
        assert_eq!(book.pages.len(), 1);
        let flow = flow_at(&source, Vec2::new(1600.0, 700.0), 80.0);
        assert!(flow.blocks.iter().all(|b| b.size == 80.0));
    }

    #[test]
    fn writing_progress_only_grows() {
        let t = Timing::new(5.0, 2.0);
        assert_eq!((t.progress(0.0), t.strength(4.9)), (0.0, 0.0));
        let shares: Vec<f32> = (0..=30)
            .map(|i| t.progress(4.5 + 0.1 * f64::from(i)))
            .collect();
        assert!(shares.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!((shares[0], shares[30]), (0.0, 1.0));
        assert_eq!(Timing::new(5.0, 0.0).progress(5.0), 1.0);
    }

    #[test]
    fn unsynced_pages_are_written_as_they_start() {
        let pages = [0..2, 2..4];
        let t = plain_timings(&pages, &[20.0; 4], Some(100.0));
        assert_eq!((t[0].start, t[2].start), (0.0, 50.0));
        assert!((t[0].written - t[1].start).abs() < 1e-6);
        assert!(t[1].written < t[1].leaves && t[1].leaves < t[2].start);
        assert_eq!((t[0].strength(20.0), t[0].strength(50.0)), (1.0, 0.0));
        let t = plain_timings(&pages, &[20.0; 4], None);
        assert!(t[1].written.is_finite() && t[2].start.is_infinite());
    }

    #[test]
    fn everything_below_the_header_keeps_to_the_left_half() {
        use crate::player::{PlayerState, SongInfo};
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let long = "A Very Long Title That Goes On And On, WWWWWWWWWWWWWWWWWWWW (Remastered)";
        let song = SongInfo {
            id: 1,
            file: "long.flac".into(),
            title: long.repeat(2),
            artist: long.repeat(2),
            album: String::new(),
            duration: None,
            origin: crate::player::Origin::Mpd,
        };
        let player = PlayerState::snapshot(song, Default::default(), PlayState::Paused);
        for (scale, up_next_size) in [(1.0, 1.0), (4.0, 4.0)] {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1840.0, 1000.0));
                let view = View {
                    sizes: TextSizes {
                        title: scale,
                        artist: scale,
                        lyrics: scale,
                        clock: scale,
                    },
                    up_next_size,
                    ..test_view(&player)
                };
                let up_next = UpNext::new(ui, screen, &view);
                let sheet = Sheet::new(ui.painter(), screen, &up_next, &view);
                let half = screen.width() * LEFT_HALF;
                // Only the title and artist run past it: to the card's place, or to the page's
                // margin with a card so large that they move below it.
                let limit = if up_next_size > 1.0 {
                    sheet.right
                } else {
                    up_next.rect().left() - 1000.0 * CARD_GAP
                };
                let x = sheet.cover.right() + 1000.0 * HEADER_GAP;
                let [title, artist] = sheet.header.as_ref().expect("header");
                for text in [title, artist] {
                    assert!(text.is_cut() && x + text.shown_width() <= limit + 0.1);
                }
                assert!((title.size - 1000.0 * TITLE_SIZE * scale * MIN_HEADING).abs() < 0.01);
                assert!(artist.size < title.size);
                assert!(sheet.page.right() <= half + 0.1 && sheet.page.height() > 0.0);
                assert!(sheet.right - sheet.clock_width > half);
                // Letters reach no further than the room left for them.
                let words = Words::measure(ui.painter(), long);
                let largest = 1000.0 * LYRICS_SIZE * scale;
                let steps = read_steps([(None, long)].into_iter()).1;
                let size = sheet.page.size();
                let words = [words];
                let book = Book::new(&steps, &words, size, largest, true);
                let flow = Flow::new(&steps, &words, &[50.0], size, largest, false);
                let block = &flow.blocks[0];
                let sung = (block.lines[0].clone(), block.size);
                for (rows, size) in book.rows.iter().chain([&sung]) {
                    for row in rows {
                        let ink = lay_out(ui.painter(), row, *size).mesh_bounds.right();
                        assert!(sheet.page.left() + ink <= half + 0.5, "{row}: {ink}");
                    }
                }
            });
            output.textures_delta.clear();
        }
    }

    /// Longer than the left half of a 16:9 window holds, and short enough for the room up to the
    /// Up next card's place.
    const LONG_TITLE: &str = "Lanterns Drifting Over the Winter Harbour (Live at Pier Nine)";
    const LONG_ARTIST: &str = "Marigold Fennimore, Tobias Quill & The Slow Swimmers of Lake Aurel";

    /// Windows of the common shapes, the last one just wide enough for a right half.
    const WIDE_WINDOWS: [Vec2; 4] = [
        WIDE,
        Vec2::new(1366.0, 768.0),
        Vec2::new(2560.0, 1080.0),
        Vec2::new(1297.0, 1080.0),
    ];

    /// A player at `now` of 100 seconds of a song with another one queued.
    fn titled(title: &str, artist: &str, now: f64) -> PlayerState {
        let mut player = player_at(now, Some(100.0));
        player.next = player.current.clone();
        let song = player.current.as_mut().expect("song");
        song.title = title.into();
        song.artist = artist.into();
        player
    }

    /// The Up next card and the page laid out in a window of this `size`, once the card has
    /// settled.
    fn laid_out(ctx: &egui::Context, size: Vec2, view: &View) -> (UpNext, Sheet) {
        let mut laid_out = None;
        for _ in 0..3 {
            let input = egui::RawInput {
                time: Some(ctx.input(|i| i.time) + 1.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                let up_next = UpNext::new(ui, screen, view);
                let sheet = Sheet::new(ui.painter(), screen, &up_next, view);
                laid_out = Some((up_next, sheet));
            });
            output.textures_delta.clear();
        }
        laid_out.expect("frame")
    }

    /// Where the title and artist show: from the cover's edge to the end of the longer one.
    fn header_area(sheet: &Sheet, unit: f32) -> Rect {
        let [title, artist] = sheet.header.as_ref().expect("header");
        let height = title.galley.size().y + unit * 0.004 + artist.galley.size().y;
        let left = sheet.cover.right() + unit * HEADER_GAP;
        let top = (sheet.cover.center().y - height / 2.0).max(sheet.cover.top());
        let width = title.shown_width().max(artist.shown_width());
        Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height))
    }

    #[test]
    fn long_titles_and_artists_run_past_the_left_half() {
        let ctx = with_fonts();
        for size in [WIDE, Vec2::new(1366.0, 768.0)] {
            let unit = size.y;
            let player = titled(LONG_TITLE, LONG_ARTIST, 25.0);
            let (_, sheet) = laid_out(&ctx, size, &test_view(&player));
            let [title, artist] = sheet.header.as_ref().expect("header");
            let x = sheet.cover.right() + unit * HEADER_GAP;
            for (text, full) in [(title, TITLE_SIZE), (artist, ARTIST_SIZE)] {
                assert!((text.size - unit * full).abs() < 0.01);
                assert!(!text.is_cut());
                assert!(x + text.shown_width() > size.x * LEFT_HALF, "{size}");
            }
            // Everything below them stays where it is with short ones.
            let player = titled("Title", "Artist", 25.0);
            let (_, short) = laid_out(&ctx, size, &test_view(&player));
            assert_eq!(sheet.page, short.page);
            assert_eq!(sheet.page.right(), size.x * LEFT_HALF);
        }
    }

    #[test]
    fn longer_titles_shrink_and_then_fade_before_the_cards_place() {
        let ctx = with_fonts();
        let (full, unit) = (WIDE.y * TITLE_SIZE, WIDE.y);
        let at = |title: &str| {
            let player = titled(title, "Artist", 25.0);
            let (up_next, sheet) = laid_out(&ctx, WIDE, &test_view(&player));
            let limit = up_next.rect().left() - unit * CARD_GAP;
            let end = header_area(&sheet, unit).right();
            let [title, artist] = sheet.header.expect("header");
            // The artist shrinks along.
            let share = artist.size / (unit * ARTIST_SIZE);
            assert!((share - title.size / full).abs() < 1e-3);
            (title, end, limit)
        };
        let (title, end, limit) = at(&format!("{LONG_TITLE} {}", &LONG_TITLE[..16]));
        assert!(title.size < full && title.size > full * MIN_HEADING);
        assert!(!title.is_cut() && end <= limit && end > limit - unit * 0.03);
        let (title, end, limit) = at(&LONG_TITLE.repeat(3));
        assert_eq!(title.size, full * MIN_HEADING);
        assert!(title.is_cut() && (end - limit).abs() < 0.01);
        // Nothing is left of the letters at the limit.
        let row = &title.galley.rows[0];
        let vertices = &row.row.visuals.mesh.vertices;
        let past = |v: &&Vertex| row.pos.x + v.pos.x >= title.shown_width();
        assert!(vertices.iter().filter(past).count() > 0);
        assert!(vertices.iter().filter(past).all(|v| v.color.a() == 0));
    }

    #[test]
    fn the_title_and_artist_never_meet_the_card() {
        let ctx = with_fonts();
        let long = "WM ".repeat(60);
        for size in WIDE_WINDOWS {
            assert!(is_wide(size));
            let unit = size.y;
            for (card, text) in [(1.0, 1.0), (2.0, 1.0), (4.0, 1.0), (1.0, 2.0)] {
                let at = |now: f64| {
                    let player = titled(&long, &long, now);
                    let view = View {
                        up_next_size: card,
                        sizes: TextSizes {
                            title: text,
                            artist: text,
                            ..TextSizes::default()
                        },
                        ..test_view(&player)
                    };
                    laid_out(&ctx, size, &view)
                };
                let case = format!("{size} {card} {text}");
                let (hidden, before) = at(25.0);
                let (shown, after) = at(95.0);
                assert_eq!((hidden.shown(), shown.shown()), (0.0, 1.0), "{case}");
                assert_eq!(hidden.rect(), shown.rect(), "{case}");
                let area = header_area(&after, unit);
                let clear = shown.rect().expand(unit * CARD_GAP - 0.1);
                assert!(!area.intersects(clear), "{case}: {area}");
                assert!(area.right() <= after.right + 0.1, "{case}");
                // The size stays, and the place too unless the card needs it.
                let sizes = |sheet: &Sheet| {
                    let [title, artist] = sheet.header.as_ref().expect("header");
                    [title, artist].map(|t| (t.size, t.shown_width()))
                };
                assert_eq!(sizes(&before), sizes(&after), "{case}");
                let left_half = size.x * LEFT_HALF;
                if shown.rect().left() - unit * CARD_GAP >= left_half {
                    assert_eq!(before.cover, after.cover, "{case}");
                    assert_eq!(header_area(&before, unit), area, "{case}");
                } else {
                    assert!(area.top() > shown.rect().bottom(), "{case}");
                    assert!((area.right() - after.right).abs() < 0.1, "{case}");
                }
                assert_eq!(before.page, after.page, "{case}");
                // The notes begin below it, with and without the card.
                let player = titled(&long, &long, 95.0);
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                let notes = notes_area(screen, &after, &shown, &test_view(&player));
                for sheet in [&before, &after] {
                    let area = header_area(sheet, unit);
                    assert!(notes.top() > area.bottom() + unit * 0.05, "{case}");
                }
            }
        }
    }

    #[test]
    fn tall_and_square_windows_give_the_title_their_full_width() {
        let ctx = with_fonts();
        let long = LONG_TITLE.repeat(3);
        let player = titled(&long, &long, 25.0);
        for size in [
            Vec2::new(1080.0, 1920.0),
            Vec2::splat(1080.0),
            Vec2::new(1296.0, 1080.0),
        ] {
            assert!(!is_wide(size));
            let (_, sheet) = laid_out(&ctx, size, &test_view(&player));
            let end = header_area(&sheet, size.min_elem()).right();
            assert!((end - size.x * 0.92).abs() < 0.1, "{size}: {end}");
            assert_eq!(sheet.page.right(), sheet.right);
        }
    }

    #[test]
    fn exported_frames_set_the_title_like_the_display() {
        let long = LONG_TITLE.repeat(3);
        for (title, artist) in [(LONG_TITLE, LONG_ARTIST), (&long, &long)] {
            let player = titled(title, artist, 25.0);
            let [display, clip] = [false, true].map(|capture| {
                let view = View {
                    capture,
                    show_clock: false,
                    lyrics: LyricsState::Found(Arc::new(encore::lyrics::lrc::parse_lrc(SUNG))),
                    ..test_view(&player)
                };
                drawn(&with_fonts(), WIDE, 0.0, &view)
            });
            assert!(display == clip);
        }
    }

    #[test]
    fn bottom_padding_matches_the_top() {
        use crate::player::{PlayerState, SongInfo};
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let song = SongInfo {
            id: 1,
            file: "a.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: None,
            origin: crate::player::Origin::Mpd,
        };
        let player = PlayerState::snapshot(song, Default::default(), PlayState::Paused);
        for (w, h) in [
            (1920.0, 1080.0),
            (1840.0, 1000.0),
            (1080.0, 1920.0),
            (1080.0, 1080.0),
        ] {
            for scale in [0.5, 1.0, 4.0] {
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
                    let view = View {
                        sizes: TextSizes {
                            artist: scale,
                            clock: scale,
                            ..TextSizes::default()
                        },
                        ..test_view(&player)
                    };
                    let up_next = UpNext::new(ui, screen, &view);
                    let sheet = Sheet::new(ui.painter(), screen, &up_next, &view);
                    let padding = sheet.cover.top();
                    assert!((h - sheet.footer - padding).abs() < 0.01);
                    if w > h {
                        assert_eq!(sheet.signature, sheet.footer);
                    } else {
                        assert!(sheet.signature < sheet.footer);
                    }
                    // The letters stand on that line, and the lyrics end above them.
                    let galley = lay_out(ui.painter(), "Hxn", sheet.signature_size);
                    let ink = galley.mesh_bounds;
                    let base = baseline(&galley);
                    assert!(
                        (ink.bottom() - base).abs() < sheet.signature_size * 0.1 + 1.0,
                        "{ink} {base} {}",
                        sheet.signature_size
                    );
                    let top = sheet.signature - (base - ink.top());
                    assert!(sheet.page.bottom() < top, "{} {top}", sheet.page.bottom());
                });
                output.textures_delta.clear();
            }
        }
    }

    /// Performers of `lyrics`, given for each sung line; "" is the song's artist.
    fn performed(lyrics: &Lyrics, names: &[&str]) -> Singers {
        let sung = singers::sung(lyrics);
        assert_eq!(sung.len(), names.len());
        let pasted: String = sung
            .iter()
            .zip(names)
            .map(|((_, text), name)| format!("[Verse: {name}]\n{text}\n"))
            .collect();
        Singers::from_pasted(&pasted, lyrics).expect("performers")
    }

    /// Lines ten seconds apart from 0:10 on, with a gap before the last one.
    const SUNG: &str = "[00:10.00]Lanterns over water\n[00:20.00]Harbour bells are ringing\n\
        [00:30.00]Paper boats go sailing\n[00:40.00]Nobody remembers\n[00:50.00]\n\
        [01:00.00]Morning finds the island\n";
    const TURNS: [&str; 5] = ["Ana", "Ana", "Bo", "", "Bo"];

    /// A signature as painted: name, opacity, font size and where its line of text shows.
    type Signed = (String, f32, f32, Rect);

    /// The signatures on the page of a song by "Artist" at `now` seconds.
    fn signed(now: f64, lyrics: &Lyrics, singers: Option<&Singers>, capture: bool) -> Vec<Signed> {
        let found = |shape: ClippedShape| match shape.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("~ ") => {
                let size = text.galley.job.sections[0].format.font_id.size;
                let shows = Rect::from_min_size(text.pos, text.galley.size());
                let shows = shows.intersect(shape.clip_rect);
                let name = text.galley.text().trim_start_matches("~ ").to_owned();
                Some((name, text.opacity_factor / QUIET_ALPHA, size, shows))
            }
            _ => None,
        };
        let shapes = painted(now, lyrics, singers, capture);
        shapes.into_iter().filter_map(found).collect()
    }

    /// Everything on that page.
    fn painted(
        now: f64,
        lyrics: &Lyrics,
        singers: Option<&Singers>,
        capture: bool,
    ) -> Vec<ClippedShape> {
        let player = player_at(now, None);
        let view = View {
            lyrics: LyricsState::Found(Arc::new(lyrics.clone())),
            singers,
            capture,
            now: Default::default(),
            ..test_view(&player)
        };
        drawn(&with_fonts(), Vec2::new(1840.0, 1000.0), 0.0, &view)
    }

    /// A context with the app's fonts.
    fn with_fonts() -> egui::Context {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        ctx
    }

    /// A player paused at `now` seconds of a song by "Artist".
    fn player_at(now: f64, duration: Option<f64>) -> PlayerState {
        let song = SongInfo {
            id: 1,
            file: "a.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: duration.map(Duration::from_secs_f64),
            origin: crate::player::Origin::Mpd,
        };
        PlayerState::snapshot(song, Duration::from_secs_f64(now), PlayState::Paused)
    }

    /// The shapes of a frame of this `size` drawn `time` seconds after the start.
    fn drawn(ctx: &egui::Context, size: Vec2, time: f64, view: &View) -> Vec<ClippedShape> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| draw(ui, view));
        });
        output.textures_delta.clear();
        output.shapes
    }

    /// The text of a shape painted in the font `family`.
    fn text_in<'a>(shape: &'a ClippedShape, family: &str) -> Option<&'a TextShape> {
        match &shape.shape {
            egui::Shape::Text(text) => {
                let font = &text.galley.job.sections.first()?.format.font_id;
                (font.family == FontFamily::Name(family.into())).then_some(text)
            }
            _ => None,
        }
    }

    /// Whether a shape belongs to the notes.
    fn is_note(shape: &ClippedShape) -> bool {
        text_in(shape, BOOK).is_some() || text_in(shape, BOOK_ITALIC).is_some()
    }

    /// The heading, text and credit of the note among `shapes`.
    fn note(shapes: &[ClippedShape]) -> Option<[&TextShape; 3]> {
        let parts: Vec<_> = shapes.iter().filter(|s| is_note(s)).collect();
        if parts.is_empty() {
            return None;
        }
        assert_eq!(parts.len(), 3);
        Some([
            text_in(parts[0], BOOK_ITALIC).expect("heading"),
            text_in(parts[1], BOOK).expect("text"),
            text_in(parts[2], BOOK).expect("credit"),
        ])
    }

    /// The heading of the note among `shapes` and how far it has faded in.
    fn headed(shapes: &[ClippedShape]) -> Option<(&str, f32)> {
        let [heading, text, _] = note(shapes)?;
        let shown = text.opacity_factor / notes::TEXT_INK;
        Some((heading.galley.text(), shown))
    }

    /// A page on [`SUNG`] with notes on the lines "Harbour bells" at 0:20 and "Paper boats" at
    /// 0:30, and with an About text when `about` is set.
    fn notes_page(about: bool) -> Page {
        let note = |line, lemma: &str, text: &str| Note {
            line,
            lemma: lemma.into(),
            text: vec![vec![text.into()]],
            verified: false,
            votes: 0,
        };
        let sentence = "The harbour was drawn from memory.".to_owned();
        Page {
            id: if about { 1 } else { 2 },
            url: None,
            about: if about { vec![vec![sentence]] } else { vec![] },
            notes: vec![
                note(1, "Harbour bells", "They ring for the evening ferry."),
                note(2, "Paper boats", "Folded from old timetables."),
            ],
        }
    }

    const WIDE: Vec2 = Vec2::new(1920.0, 1080.0);

    /// A view of [`SUNG`] with `page`.
    fn notes_view<'a>(player: &'a PlayerState, page: &'a Page) -> View<'a> {
        View {
            lyrics: LyricsState::Found(Arc::new(encore::lyrics::lrc::parse_lrc(SUNG))),
            notes: Some(page),
            now: Default::default(),
            ..test_view(player)
        }
    }

    #[test]
    fn notes_keep_clear_of_the_card_the_clock_and_the_lyrics() {
        let player = player_at(25.0, None);
        for screen in [WIDE, Vec2::new(2560.0, 1080.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, screen);
            // At size 3 the card reaches below the header of the wider window without moving it.
            for (card, clock) in [(1.0, 1.0), (3.0, 1.0), (4.0, 1.0), (1.0, 4.0), (4.0, 4.0)] {
                let mut output = with_fonts().run_ui(Default::default(), |ui| {
                    let view = View {
                        sizes: TextSizes {
                            clock,
                            ..TextSizes::default()
                        },
                        up_next_size: card,
                        ..test_view(&player)
                    };
                    let up_next = UpNext::new(ui, screen, &view);
                    let sheet = Sheet::new(ui.painter(), screen, &up_next, &view);
                    let area = notes_area(screen, &sheet, &up_next, &view);
                    let unit = screen.height();
                    let case = format!("{screen} {card} {clock}: {area}");
                    assert!(area.top() > up_next.rect().bottom(), "{case}");
                    assert!(area.top() >= sheet.page.top(), "{case}");
                    let size = unit * CLOCK_SIZE * clock;
                    let galley = fit_text(
                        ui.painter(),
                        "Wed 28 Dec  08:58",
                        display_light,
                        size,
                        sheet.clock_width,
                        INK,
                    );
                    let clock_top = sheet.footer - baseline(&galley) + galley.mesh_bounds.top();
                    assert!(area.bottom() < clock_top, "{case}");
                    assert!(area.left() > screen.width() * LEFT_HALF + unit * 0.05);
                    assert!(area.right() <= sheet.right, "{case}");
                    assert!(area.width() <= unit * 0.8 + 0.01, "{case}");
                    assert!(area.width() > unit * 0.6, "{case}");
                    if card.max(clock) == 1.0 {
                        assert!(area.height() > unit * 0.5, "{case}");
                    }
                });
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn notes_show_only_beside_a_song_in_wide_windows() {
        let page = notes_page(true);
        let player = player_at(25.0, None);
        let at = |size: Vec2, view: View| headed(&drawn(&with_fonts(), size, 0.0, &view)).is_some();
        let view = || notes_view(&player, &page);
        for size in [WIDE, Vec2::new(2560.0, 1080.0), Vec2::new(1440.0, 1080.0)] {
            assert!(is_wide(size) && at(size, view()), "{size}");
        }
        for size in [
            Vec2::new(1080.0, 1920.0),
            Vec2::splat(1080.0),
            Vec2::new(1290.0, 1080.0),
        ] {
            assert!(!is_wide(size) && !at(size, view()), "{size}");
        }
        let without = |change: fn(&mut View)| {
            let mut view = view();
            change(&mut view);
            view
        };
        assert!(at(WIDE, without(|v| v.capture = true)));
        assert!(!at(WIDE, without(|v| v.notes = None)));
        let nothing = PlayerState::default();
        assert!(!at(WIDE, notes_view(&nothing, &page)));
        let mut stopped = player_at(25.0, None);
        stopped.state = PlayState::Stopped;
        assert!(!at(WIDE, notes_view(&stopped, &page)));
    }

    #[test]
    fn a_note_is_level_with_the_line_being_sung() {
        let page = notes_page(true);
        let line = |text: &TextShape| text.pos.y + baseline(&text.galley);
        for size in [WIDE, Vec2::new(2560.0, 1440.0), Vec2::new(1440.0, 1080.0)] {
            for (lyrics, card) in [(0.5, 1.0), (1.0, 1.0), (1.5, 1.0), (1.0, 2.0)] {
                for writing in [LyricsWriting::Ahead, LyricsWriting::Highlight] {
                    for (now, words) in [(28.0, "Harbour"), (38.0, "Paper")] {
                        let player = player_at(now, None);
                        let mut view = notes_view(&player, &page);
                        view.lyrics_writing = writing;
                        view.sizes.lyrics = lyrics;
                        view.up_next_size = card;
                        let shapes = drawn(&with_fonts(), size, 0.0, &view);
                        let sung = shapes
                            .iter()
                            .filter_map(|s| text_in(s, HANDWRITING))
                            .find(|t| t.galley.text().starts_with(words))
                            .expect("line being sung");
                        let [heading, ..] = note(&shapes).expect("note");
                        assert!(heading.galley.text().starts_with(words));
                        let case = format!("{size} {lyrics} {card} {writing:?} {now}");
                        let (sung, heading) = (line(sung), line(heading));
                        assert!((sung - heading).abs() <= 1.0, "{case}: {sung} {heading}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_note_stays_in_one_place_with_live_writing() {
        let page = notes_page(true);
        let places: Vec<f32> = [25.0, 35.0, 45.0]
            .into_iter()
            .map(|now| {
                let player = player_at(now, None);
                let mut view = notes_view(&player, &page);
                view.lyrics_writing = LyricsWriting::Live;
                let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
                let [heading, ..] = note(&shapes).expect("note");
                heading.pos.y + baseline(&heading.galley)
            })
            .collect();
        assert!(places.iter().all(|y| *y == places[0]), "{places:?}");
        // About where the line being sung rests in the other modes.
        let player = player_at(25.0, None);
        let shapes = drawn(&with_fonts(), WIDE, 0.0, &notes_view(&player, &page));
        let [heading, ..] = note(&shapes).expect("note");
        let ahead = heading.pos.y + baseline(&heading.galley);
        assert!(
            (places[0] - ahead).abs() < 1080.0 * 0.03,
            "{places:?} {ahead}"
        );
    }

    #[test]
    fn a_note_starts_below_an_enlarged_card() {
        let page = notes_page(true);
        for now in [5.0, 25.0] {
            let player = player_at(now, None);
            let mut view = notes_view(&player, &page);
            view.up_next_size = 4.0;
            let mut card = Rect::NOTHING;
            let mut output = with_fonts().run_ui(Default::default(), |ui| {
                card = UpNext::new(ui, Rect::from_min_size(Pos2::ZERO, WIDE), &view).rect();
            });
            output.textures_delta.clear();
            let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
            let [heading, ..] = note(&shapes).expect("note");
            assert!(heading.pos.y > card.bottom(), "{} {card}", heading.pos.y);
        }
    }

    #[test]
    fn notes_fade_with_the_position_alone() {
        let page = notes_page(true);
        let bare = notes_page(false);
        for motion in [true, false] {
            let ctx = with_fonts();
            let at = |now: f64, page: &Page| {
                let player = player_at(now, None);
                let mut view = notes_view(&player, page);
                view.motion = motion;
                let shapes = drawn(&ctx, WIDE, 0.0, &view);
                headed(&shapes).map(|(heading, shown)| (heading.to_owned(), shown))
            };
            let check = |now: f64, heading: &str, shown: f32| {
                let (seen, alpha) = at(now, &page).expect("note");
                assert_eq!(seen, heading, "at {now}");
                assert!((alpha - shown).abs() < 1e-3, "{alpha} at {now}");
            };
            check(0.0, "About this song", 0.0);
            check(0.3, "About this song", 0.5);
            check(0.6, "About this song", 1.0);
            check(10.0, "About this song", 1.0);
            check(19.65, "About this song", 1.0);
            check(19.825, "About this song", 0.5);
            check(20.0, "Harbour bells", 0.0);
            check(20.3, "Harbour bells", 0.5);
            check(25.0, "Harbour bells", 1.0);
            check(29.825, "Harbour bells", 0.5);
            check(30.0, "Paper boats", 0.0);
            check(500.0, "Paper boats", 1.0);
            // Seeking back lands in the middle of an entry.
            check(25.0, "Harbour bells", 1.0);
            check(5.0, "About this song", 1.0);
            // Nothing before the first note without an About text.
            let ctx = with_fonts();
            let player = player_at(19.9, None);
            let shapes = drawn(&ctx, WIDE, 0.0, &notes_view(&player, &bare));
            assert_eq!(headed(&shapes), None);
        }
    }

    #[test]
    fn a_page_that_arrives_late_fades_in_once() {
        let (first, second) = (notes_page(true), notes_page(false));
        let ctx = with_fonts();
        let player = player_at(25.0, None);
        let mut time = 0.0;
        let mut shown = |page: Option<&Page>| {
            time += 0.05;
            let mut view = notes_view(&player, &first);
            view.notes = page;
            headed(&drawn(&ctx, WIDE, time, &view)).map(|h| h.1)
        };
        assert_eq!(shown(None), None);
        for page in [&first, &second] {
            let seen: Vec<f32> = (0..40).filter_map(|_| shown(Some(page))).collect();
            assert_eq!(seen.len(), 40);
            assert_eq!((seen[0], seen[39]), (0.0, 1.0), "{seen:?}");
            assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
            assert!(seen.iter().any(|s| (0.2..0.8).contains(s)), "{seen:?}");
        }
    }

    #[test]
    fn a_paused_song_keeps_its_note() {
        let page = notes_page(true);
        let ctx = with_fonts();
        let mut player = player_at(25.0, None);
        for (state, times) in [
            (PlayState::Playing, [0.0, 1.0, 2.0]),
            (PlayState::Paused, [3.0, 60.0, 3600.0]),
        ] {
            player.state = state;
            for time in times {
                let shapes = drawn(&ctx, WIDE, time, &notes_view(&player, &page));
                assert_eq!(headed(&shapes), Some(("Harbour bells", 1.0)));
            }
        }
    }

    #[test]
    fn the_about_text_stands_beside_a_title_page() {
        let page = notes_page(true);
        let player = player_at(25.0, None);
        for (enabled, lyrics) in [
            (true, LyricsState::NotFound),
            (false, LyricsState::NotFound),
            (
                true,
                LyricsState::Found(Arc::new(Lyrics::Plain(vec!["a".into()]))),
            ),
        ] {
            let mut view = notes_view(&player, &page);
            view.lyrics_enabled = enabled;
            view.lyrics = lyrics;
            let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
            assert_eq!(headed(&shapes), Some(("About this song", 1.0)));
        }
    }

    #[test]
    fn an_about_text_of_usual_length_is_shown_whole() {
        let sentences: Vec<String> = (1..=10)
            .map(|i| format!("Sentence {i} tells of a boat, a bell and my long evening."))
            .collect();
        let text = sentences.join(" ");
        assert_eq!(text.len(), 560);
        let page = Page {
            id: 3,
            url: None,
            about: vec![sentences[..5].to_vec(), sentences[5..].to_vec()],
            notes: vec![],
        };
        let player = player_at(25.0, None);
        for size in [WIDE, Vec2::new(1440.0, 1080.0)] {
            let shapes = drawn(&with_fonts(), size, 0.0, &notes_view(&player, &page));
            let [_, text, _] = note(&shapes).expect("note");
            for sentence in &sentences {
                assert!(text.galley.text().contains(sentence), "{size} {sentence}");
            }
        }
    }

    #[test]
    fn notes_leave_everything_else_as_it_is() {
        let page = notes_page(true);
        for writing in LyricsWriting::ALL {
            for (now, lyrics) in [
                (5.0, true),
                (20.2, true),
                (25.0, true),
                (96.0, true),
                (25.0, false),
            ] {
                let mut player = player_at(now, Some(100.0));
                player.next = player.current.clone();
                let mut view = notes_view(&player, &page);
                view.lyrics_writing = writing;
                view.lyrics_enabled = lyrics;
                let mut with = drawn(&with_fonts(), WIDE, 0.0, &view);
                assert!(note(&with).is_some(), "{now}");
                view.notes = None;
                let without = drawn(&with_fonts(), WIDE, 0.0, &view);
                with.retain(|s| !is_note(s));
                assert!(with == without, "{writing:?} at {now}");
            }
        }
    }

    /// Synced lyrics whose first line, `text`, is sung at `first` seconds.
    fn sung_from(first: u32, text: &str) -> LyricsState {
        let at = |s: u32| format!("[{:02}:{:02}.00]", s / 60, s % 60);
        let source = format!("{}{text}\n{}Harbour bells\n", at(first), at(first + 8));
        LyricsState::Found(Arc::new(encore::lyrics::lrc::parse_lrc(&source)))
    }

    /// A player as [`player_at`] gives it, with a song that has the drawing of this number.
    fn player_with(doodle: usize, now: f64, duration: Option<f64>) -> PlayerState {
        let mut player = player_at(now, duration);
        let song = player.current.as_mut().expect("song");
        for i in 0.. {
            song.title = format!("Title {i}");
            if doodles::of_song(song) == doodle {
                break;
            }
        }
        player
    }

    /// Art of the song of [`player_at`] with a cover of this size.
    fn art(ctx: &egui::Context, width: u32, height: u32) -> ArtTextures {
        art_of(ctx, "a.flac", width, height)
    }

    /// Art of the song in `file` with a cover of this size.
    fn art_of(ctx: &egui::Context, file: &str, width: u32, height: u32) -> ArtTextures {
        let cover = image::RgbImage::from_pixel(width, height, image::Rgb([150, 60, 90]));
        crate::art::upload(ctx, file, crate::art::cover_images(cover.into(), None))
    }

    /// The shapes of the drawing before the first line, where nothing else is a mesh without a
    /// texture.
    fn doodle(shapes: &[ClippedShape]) -> Vec<&Mesh> {
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.as_ref()),
                _ => None,
            })
            .filter(|mesh| mesh.texture_id == egui::TextureId::default())
            .collect()
    }

    /// The shapes painted with the cover on a drawing.
    fn pictures<'a>(
        shapes: &'a [ClippedShape],
        art: &ArtTextures,
    ) -> impl Iterator<Item = &'a Mesh> {
        let cover = art.cover.id();
        shapes.iter().filter_map(move |s| match &s.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == cover => Some(mesh.as_ref()),
            _ => None,
        })
    }

    /// Opacity of the drawing, from its strongest line. 0 without one.
    fn doodle_ink(shapes: &[ClippedShape]) -> f32 {
        let vertices = doodle(shapes).into_iter().flat_map(|m| &m.vertices);
        let ink = vertices.map(|v| v.color.a()).max();
        f32::from(ink.unwrap_or(0)) / 255.0
    }

    /// Seconds into the song from which on a drawing's lines are in full ink. The record's are
    /// from the start, as it draws itself line by line.
    fn in_full_ink(doodle: usize) -> f64 {
        if doodle == 0 {
            0.6
        } else {
            1.6
        }
    }

    /// Whether lyrics are on the page, as far as they are written.
    fn has_writing(shapes: &[ClippedShape]) -> bool {
        let lyrics = |s: &ClippedShape| {
            text_in(s, HANDWRITING).is_some_and(|t| !t.galley.text().starts_with("~ "))
        };
        shapes.iter().any(lyrics)
    }

    /// A view of `lyrics` in one way of writing.
    fn before_view(player: &PlayerState, lyrics: LyricsState, writing: LyricsWriting) -> View<'_> {
        View {
            lyrics,
            lyrics_writing: writing,
            now: Default::default(),
            ..test_view(player)
        }
    }

    #[test]
    fn a_drawing_shows_before_the_first_line_and_never_meets_its_writing() {
        let ctx = with_fonts();
        for number in 0..doodles::count() {
            for writing in LyricsWriting::ALL {
                for text in ["Lanterns over water", "♪"] {
                    for motion in [true, false] {
                        let at = |now: f64| {
                            let player = player_with(number, now, Some(100.0));
                            let lyrics = sung_from(20, text);
                            let mut view = before_view(&player, lyrics, writing);
                            view.motion = motion;
                            let shapes = drawn(&ctx, WIDE, 0.0, &view);
                            (doodle_ink(&shapes), has_writing(&shapes))
                        };
                        let case = format!("{number} {writing:?} {text} {motion}");
                        // When something that comes to pass before the line is sung does.
                        let when = |passed: &dyn Fn(f64) -> bool| {
                            let (mut before, mut after) = (14.0, 19.9);
                            assert!(!passed(before) && passed(after), "{case}");
                            while after - before > 0.005 {
                                let middle = (before + after) / 2.0;
                                if passed(middle) {
                                    after = middle;
                                } else {
                                    before = middle;
                                }
                            }
                            after
                        };
                        let written = when(&|now| at(now).1);
                        // By the time the pen shows its first ink it has just started.
                        let live = writing == LyricsWriting::Live;
                        let (from, to) = if live { (19.8, 19.95) } else { (15.0, 19.0) };
                        assert!((from..to).contains(&written), "{case}: {written}");
                        let gone = when(&|now| at(now).0 == 0.0);
                        // The last of its fade is too faint to be painted.
                        let end = written - 0.3;
                        assert!((end - 0.15..=end + 0.01).contains(&gone), "{case}: {gone}");
                        assert_eq!(at(0.39).0, 0.0, "{case}");
                        if motion {
                            assert!(at(0.6).0 > 0.05, "{case}");
                            assert!(at(in_full_ink(number)).0 > 0.99, "{case}");
                        } else {
                            assert!((at(0.7).0 - 0.5).abs() < 0.02, "{case}");
                        }
                        for now in [1.6, 7.0, end - 0.92] {
                            assert!(at(now).0 > 0.99, "{case} at {now}");
                        }
                        let halfway = at(end - 0.45).0;
                        assert!((halfway - 0.5).abs() < 0.05, "{case}: {halfway}");
                        // Nothing of it is left from there on.
                        for now in [gone + 0.01, written, 20.5, 25.0, 60.0, 99.0] {
                            // The highlighter's strokes are meshes too.
                            if now < 20.0 || writing != LyricsWriting::Highlight {
                                assert_eq!(at(now).0, 0.0, "{case} at {now}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn songs_without_a_long_intro_or_synced_lyrics_have_no_drawing() {
        let ctx = with_fonts();
        let plain = Lyrics::Plain(vec!["Lanterns over water".into(), "Harbour bells".into()]);
        for number in 0..doodles::count() {
            for lyrics in [
                sung_from(0, "Lanterns over water"),
                sung_from(5, "Lanterns over water"),
                LyricsState::Found(Arc::new(plain.clone())),
                LyricsState::NotFound,
                LyricsState::Loading,
                LyricsState::Found(Arc::new(Lyrics::Synced(vec![]))),
            ] {
                for writing in [LyricsWriting::Ahead, LyricsWriting::Live] {
                    for now in [0.0, 0.5, 1.0, 2.0, 4.0, 10.0, 50.0] {
                        let player = player_with(number, now, Some(100.0));
                        let view = before_view(&player, lyrics.clone(), writing);
                        let shapes = drawn(&ctx, WIDE, now, &view);
                        assert!(doodle(&shapes).is_empty(), "{lyrics:?} at {now}");
                    }
                }
            }
            // Nor does one with its lyrics switched off, or with nothing playing.
            let player = player_with(number, 5.0, None);
            let mut view = before_view(&player, sung_from(20, "Lanterns"), LyricsWriting::Ahead);
            view.lyrics_enabled = false;
            assert!(doodle(&drawn(&with_fonts(), WIDE, 0.0, &view)).is_empty());
            let nothing = PlayerState::default();
            let view = before_view(&nothing, sung_from(20, "Lanterns"), LyricsWriting::Ahead);
            assert!(doodle(&drawn(&with_fonts(), WIDE, 0.0, &view)).is_empty());
        }
    }

    #[test]
    fn a_drawing_keeps_to_the_page() {
        let ctx = with_fonts();
        let art = art(&ctx, 90, 60);
        for number in 0..doodles::count() {
            for size in [
                WIDE,
                Vec2::new(1840.0, 1000.0),
                Vec2::new(1366.0, 768.0),
                Vec2::new(2560.0, 1080.0),
                Vec2::new(2560.0, 1440.0),
                Vec2::new(1440.0, 1080.0),
                Vec2::new(1297.0, 1080.0),
                Vec2::new(1296.0, 1080.0),
                Vec2::new(1290.0, 1080.0),
                Vec2::splat(1080.0),
                Vec2::new(1080.0, 1920.0),
            ] {
                let player = player_at(0.0, None);
                let lyrics = sung_from(20, "Lanterns");
                let view = before_view(&player, lyrics, LyricsWriting::Ahead);
                let (_, sheet) = laid_out(&ctx, size, &view);
                let page = sheet.page;
                for seconds in [5.0, 12.0, 40.0, 120.0] {
                    let stay = doodles::Stay::before(seconds + 0.7 + 1e-6, number).expect("stay");
                    let mut output = ctx.run_ui(Default::default(), |ui| {
                        // Wider than the page, so that nothing is cut off.
                        let painter = ui.painter().with_clip_rect(Rect::EVERYTHING);
                        for i in 0..(seconds / 0.7) as u32 {
                            let player = player_at(0.4 + f64::from(i) * 0.7, None);
                            let mut view = test_view(&player);
                            view.art.current = Some(&art);
                            doodles::paint(&painter, page, size.min_elem(), &view, stay, 1.0);
                        }
                    });
                    output.textures_delta.clear();
                    let mut meshes = doodle(&output.shapes);
                    let pictures: Vec<_> = pictures(&output.shapes, &art).collect();
                    assert_eq!(pictures.is_empty(), number != 1, "{size}");
                    meshes.extend(pictures);
                    assert!(meshes.len() > 50, "{size}");
                    let mut whole = Rect::NOTHING;
                    for mesh in meshes {
                        let bounds = mesh.calc_bounds();
                        assert!(
                            page.contains_rect(bounds),
                            "{number} {size} {seconds}: {bounds}"
                        );
                        whole |= bounds;
                    }
                    // It is as large as there is room for, or as it gets.
                    let unit = size.min_elem() / 1080.0;
                    let full = (whole.width() / page.width())
                        .max(whole.height() / page.height())
                        .max(whole.height() / (595.0 * 1.25 * unit));
                    assert!(full > 0.85, "{number} {size} {seconds}: {whole} in {page}");
                }
            }
        }
    }

    #[test]
    fn the_balloon_carries_the_current_cover() {
        let ctx = with_fonts();
        let (current, previous) = (art(&ctx, 160, 80), art(&ctx, 80, 80));
        let player = player_with(1, 8.0, Some(100.0));
        for size in [WIDE, Vec2::new(3840.0, 2160.0), Vec2::new(1080.0, 1920.0)] {
            let lyrics = sung_from(20, "Lanterns over water");
            let mut view = before_view(&player, lyrics, LyricsWriting::Ahead);
            view.art.current = Some(&current);
            // In the middle of the change from another song's.
            view.art.previous = Some(&previous);
            view.art.fade = 0.3;
            let shapes = drawn(&ctx, size, 0.0, &view);
            assert_eq!(pictures(&shapes, &previous).count(), 0, "{size}");
            let [picture] = pictures(&shapes, &current).collect::<Vec<_>>()[..] else {
                panic!("one picture at {size}");
            };
            let ink = picture.vertices.iter().map(|v| v.color.a()).max();
            assert_eq!(ink, Some(255));
            // As wide as high, whatever the size of the window and the shape of the cover.
            let bounds = picture.calc_bounds();
            let (middle, radius) = (bounds.center(), bounds.width() / 2.0);
            let rim = picture.vertices.iter().filter(|v| v.color.a() == 0);
            assert!(rim.clone().count() >= 64);
            for vertex in rim {
                let off = vertex.pos.distance(middle) / radius - 1.0;
                assert!(off.abs() < 0.03, "{size}: {off}");
            }
            view.art = Default::default();
            assert_eq!(
                pictures(&drawn(&ctx, size, 0.0, &view), &current).count(),
                0
            );
        }
    }

    #[test]
    fn the_balloon_never_carries_the_cover_of_another_song() {
        // On the left, on the right and in a clip.
        for (number, now, missing, capture) in [
            (1, 8.0, false, false),
            (0, 40.0, true, false),
            (1, 8.0, false, true),
        ] {
            let player = player_with(number, now, Some(200.0));
            // The picture on the drawing, all other shapes, and the colour of a filling.
            let painted = |file: &str| {
                let ctx = with_fonts();
                let art = art_of(&ctx, file, 80, 80);
                let mut view = missing_view(&player, sung_from(30, "Lanterns over water"));
                view.notes_missing = missing;
                view.capture = capture;
                view.art.current = Some(&art);
                let shapes = drawn(&ctx, WIDE, 0.0, &view);
                let pictures: Vec<_> = pictures(&shapes, &art).cloned().collect();
                let others: Vec<_> = doodle(&shapes).into_iter().cloned().collect();
                // On the right the page's colour is in it.
                let share = if missing { 0.55 } else { 1.0 };
                let ink = mix(mark_colour(&view), page_colour(&view), share);
                (pictures, others, with_alpha(ink, 0.9))
            };
            let case = format!("{number} {missing} {capture}");
            let (with, _, _) = painted("a.flac");
            assert_eq!(with.len(), 1, "{case}");
            let (without, filled, colour) = painted("b.flac");
            assert!(without.is_empty(), "{case}");
            // The filling takes the place of the picture.
            let place = with[0].calc_bounds();
            let is_filling = |mesh: &&Mesh| mesh.calc_bounds() == place;
            let filling = filled.iter().find(is_filling);
            let filling = filling.unwrap_or_else(|| panic!("{case}: no filling"));
            let ink = filling.vertices.iter().map(|v| v.color);
            let ink = ink.max_by_key(|c| c.a()).expect("ink");
            assert_eq!(ink, colour, "{case}");
        }
    }

    #[test]
    fn a_drawing_follows_the_position_alone() {
        let ctx = with_fonts();
        for number in 0..doodles::count() {
            let time = number as f64 * 1000.0;
            let at = |ctx: &egui::Context, now: f64, time: f64| {
                let player = player_with(number, now, Some(100.0));
                let lyrics = sung_from(45, "Lanterns over water");
                let view = before_view(&player, lyrics, LyricsWriting::Ahead);
                let shapes = drawn(ctx, WIDE, time, &view);
                doodle(&shapes).into_iter().cloned().collect::<Vec<_>>()
            };
            // Seeks and pauses, on one display and on another that starts there.
            for (i, now) in [30.0, 3.0, 41.0, 0.6, 50.0, 30.0, 30.0]
                .into_iter()
                .enumerate()
            {
                let seen = at(&ctx, now, (number * 1000 + i * 100) as f64);
                assert!(seen == at(&with_fonts(), now, 0.0), "{now}");
                assert_eq!(seen.is_empty(), now == 50.0);
            }
            assert!(at(&ctx, 30.0, time + 700.0) != at(&ctx, 30.3, time + 700.3));
        }
    }

    #[test]
    fn exported_frames_have_the_drawing_of_the_display() {
        for number in 0..doodles::count() {
            for size in [WIDE, Vec2::splat(1080.0), Vec2::new(1080.0, 1920.0)] {
                for motion in [true, false] {
                    for now in [0.5, 5.0, 14.9] {
                        let player = player_with(number, now, Some(100.0));
                        let [display, clip] = [false, true].map(|capture| {
                            let lyrics = sung_from(20, "Lanterns over water");
                            let view = View {
                                capture,
                                motion,
                                show_clock: false,
                                ..before_view(&player, lyrics, LyricsWriting::Ahead)
                            };
                            drawn(&with_fonts(), size, 0.0, &view)
                        });
                        assert!(display == clip, "{number} {size} {now}");
                        assert!(!doodle(&clip).is_empty(), "{number} {size} {now}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_still_drawing_does_not_move() {
        let ctx = with_fonts();
        for number in 0..doodles::count() {
            let at = |now: f64| {
                let player = player_with(number, now, None);
                let lyrics = sung_from(20, "Lanterns over water");
                let mut view = before_view(&player, lyrics, LyricsWriting::Ahead);
                view.motion = false;
                let shapes = drawn(&ctx, WIDE, 0.0, &view);
                doodle(&shapes).into_iter().cloned().collect::<Vec<_>>()
            };
            let rest = at(5.0);
            assert!(!rest.is_empty());
            for now in [1.1, 5.1, 9.7, 14.0] {
                assert!(at(now) == rest, "{now}");
            }
            // It has the same outlines while it fades.
            let fading = at(0.6);
            assert_eq!(fading.len(), rest.len());
            for (a, b) in fading.iter().zip(&rest) {
                assert_eq!(a.calc_bounds(), b.calc_bounds());
            }
        }
    }

    /// The opacity of the drawing of this number in frames 0.05 s apart by the clock, the first
    /// at `from` seconds into the song, each with a view that `change` has changed.
    fn by_the_clock(
        ctx: &egui::Context,
        number: usize,
        from: f64,
        frames: u32,
        change: impl Fn(&mut View),
    ) -> Vec<f32> {
        let start = ctx.input(|i| i.time) + 0.05;
        (0..frames)
            .map(|i| {
                let passed = f64::from(i) * 0.05;
                let player = player_with(number, from + passed, Some(100.0));
                let lyrics = sung_from(30, "Lanterns over water");
                let mut view = before_view(&player, lyrics, LyricsWriting::Ahead);
                change(&mut view);
                doodle_ink(&drawn(ctx, WIDE, start + passed, &view))
            })
            .collect()
    }

    #[test]
    fn lyrics_that_arrive_late_let_the_drawing_fade_in() {
        for number in 0..doodles::count() {
            let ctx = with_fonts();
            let loading = by_the_clock(&ctx, number, 1.0, 40, |view| {
                view.lyrics = LyricsState::Loading
            });
            assert!(loading.iter().all(|ink| *ink == 0.0));
            let found = by_the_clock(&ctx, number, 3.0, 20, |_| {});
            assert_eq!(found[0], 0.0);
            assert!(found.windows(2).all(|w| w[0] <= w[1]), "{found:?}");
            assert!(
                (found[6] - 0.5).abs() < 0.05 && found[13] > 0.99,
                "{found:?}"
            );
            // Before its time they make no difference.
            let ctx = with_fonts();
            by_the_clock(&ctx, number, 0.0, 4, |view| {
                view.lyrics = LyricsState::Loading
            });
            let found = by_the_clock(&ctx, number, 0.2, 10, |_| {});
            let always = by_the_clock(&with_fonts(), number, 0.2, 10, |_| {});
            assert_eq!(found, always);
            let first = found.iter().find(|ink| **ink > 0.0);
            assert!(
                first.is_some_and(|ink| *ink > 0.99 || number > 0),
                "{found:?}"
            );
            // In the first frame it is there at once.
            assert!(by_the_clock(&with_fonts(), number, 3.0, 1, |_| {})[0] > 0.99);
        }
    }

    #[test]
    fn switching_lyrics_off_fades_the_drawing_with_them() {
        for number in 0..doodles::count() {
            for lyrics in [sung_from(30, "Lanterns over water"), LyricsState::NotFound] {
                let ctx = with_fonts();
                assert!(by_the_clock(&ctx, number, 5.0, 3, |_| {})[2] > 0.99);
                let off = by_the_clock(&ctx, number, 5.15, 12, |view| {
                    view.lyrics_enabled = false;
                    view.lyrics = lyrics.clone();
                });
                assert!(off[0] > 0.9, "{off:?}");
                // Both the lyrics' own fade and the drawing's tell.
                assert!((0.1..0.5).contains(&off[3]), "{off:?}");
                assert!(off.windows(2).all(|w| w[0] >= w[1]), "{off:?}");
                assert!(off.iter().any(|ink| (0.1..0.9).contains(ink)), "{off:?}");
                assert!(off[8..].iter().all(|ink| *ink == 0.0), "{off:?}");
                let on = by_the_clock(&ctx, number, 6.0, 20, |_| {});
                assert!(on[0] < 0.1 && on[19] > 0.99, "{on:?}");
                assert!(on.windows(2).all(|w| w[0] <= w[1]), "{on:?}");
            }
        }
    }

    #[test]
    fn another_way_of_writing_fades_from_one_drawing_to_the_next() {
        for number in 0..doodles::count() {
            let ctx = with_fonts();
            let ahead = by_the_clock(&ctx, number, 5.0, 3, |_| {});
            assert!(ahead[2] > 0.99);
            // The same stay, so nothing happens.
            let highlight = by_the_clock(&ctx, number, 5.15, 5, |view| {
                view.lyrics_writing = LyricsWriting::Highlight;
            });
            assert!(highlight.iter().all(|ink| *ink > 0.99));
            let live = by_the_clock(&ctx, number, 5.4, 25, |view| {
                view.lyrics_writing = LyricsWriting::Live;
            });
            let empty = live.iter().position(|ink| *ink == 0.0).expect("between");
            assert!((7..=8).contains(&empty), "{live:?}");
            assert!(live[..=empty].windows(2).all(|w| w[0] >= w[1]), "{live:?}");
            assert!(live[empty..].windows(2).all(|w| w[0] <= w[1]), "{live:?}");
            assert!(live[24] > 0.99);
            // Changed and changed back, it turns around where it is.
            let ahead = by_the_clock(&ctx, number, 7.0, 4, |_| {});
            let back = by_the_clock(&ctx, number, 7.2, 14, |view| {
                view.lyrics_writing = LyricsWriting::Live;
            });
            assert!((ahead[3] - back[0]).abs() < 0.01, "{ahead:?} {back:?}");
            assert!(back.windows(2).all(|w| w[0] <= w[1]) && back[13] > 0.99);
        }
    }

    #[test]
    fn lyrics_that_move_a_little_leave_the_drawing_alone() {
        let moved = |by: f64| {
            let line = |time: f64, text: &str| encore::lyrics::LyricLine {
                time: Duration::from_secs_f64(time + by),
                text: text.into(),
            };
            let lines = vec![
                line(30.0, "Lanterns over water"),
                line(38.0, "Harbour bells"),
            ];
            LyricsState::Found(Arc::new(Lyrics::Synced(lines)))
        };
        for number in 0..doodles::count() {
            // Before the first line and in place of notes.
            for (from, left, right) in [(5.0, 1.0, 0.0), (45.0, 0.0, 0.55)] {
                let ctx = with_fonts();
                let frames = |i: u32, by: f64| {
                    let from = from + f64::from(i) * 0.15;
                    let shown = both_by_the_clock(&ctx, None, number, from, 3, |view| {
                        view.lyrics = moved(by);
                    });
                    for s in shown {
                        let off = (s.left - left).abs().max((s.right - right).abs());
                        assert!(off < 0.01, "{number} {by}: {s:?}");
                    }
                };
                // One after the other, further than a single one may go.
                for i in 0..15 {
                    frames(i, f64::from(i) * 0.1);
                }
                // As far at once, it fades.
                let back = both_by_the_clock(&ctx, None, number, from + 2.25, 8, |view| {
                    view.lyrics = moved(-0.6);
                });
                let last = back[7];
                assert!(last.left < 0.05 && last.right < 0.05, "{back:?}");
            }
        }
    }

    #[test]
    fn a_change_of_song_takes_the_drawing_away_at_once() {
        for number in 0..doodles::count() {
            let ctx = with_fonts();
            assert!(by_the_clock(&ctx, number, 5.0, 3, |_| {})[2] > 0.99);
            let next = player_with((number + 1) % doodles::count(), 5.2, Some(100.0));
            let ink = |lyrics: LyricsState| {
                let view = before_view(&next, lyrics, LyricsWriting::Ahead);
                let time = ctx.input(|i| i.time) + 0.05;
                doodle_ink(&drawn(&ctx, WIDE, time, &view))
            };
            assert_eq!(ink(LyricsState::Loading), 0.0);
            // One whose lyrics are there at once has its own drawing at once.
            assert!(by_the_clock(&ctx, number, 5.0, 3, |_| {})[0] > 0.99);
            assert!(ink(sung_from(40, "Lanterns over water")) > 0.99);
        }
    }

    #[test]
    fn a_drawing_asks_for_frames_only_while_playing() {
        for number in 0..doodles::count() {
            let ctx = with_fonts();
            let mut time = 0.0;
            let mut asks = |now: f64, state: PlayState, live: bool, frames: u32| {
                let mut asked = false;
                for _ in 0..frames {
                    time += 0.05;
                    let mut player = player_with(number, now, None);
                    player.state = state;
                    let lyrics = sung_from(30, "Lanterns over water");
                    let writing = if live {
                        LyricsWriting::Live
                    } else {
                        LyricsWriting::Ahead
                    };
                    let view = before_view(&player, lyrics, writing);
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WIDE)),
                        time: Some(time),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| {
                        egui::CentralPanel::no_frame().show(ui, |ui| draw(ui, &view));
                    });
                    output.textures_delta.clear();
                    let root = &output.viewport_output[&egui::ViewportId::ROOT];
                    asked = root.repaint_delay.is_zero();
                }
                asked
            };
            // Long enough for everything else to settle. The first line is written from about 0:27 on.
            assert!(!asks(5.0, PlayState::Paused, false, 40));
            assert!(asks(5.0, PlayState::Playing, false, 3));
            assert!(!asks(5.0, PlayState::Paused, false, 3));
            assert!(!asks(0.1, PlayState::Playing, false, 3));
            assert!(!asks(29.3, PlayState::Playing, false, 3));
            // A fade by the clock runs to its end also while paused.
            assert!(!asks(5.0, PlayState::Paused, false, 3));
            assert!(asks(5.0, PlayState::Paused, true, 3));
            assert!(!asks(5.0, PlayState::Paused, true, 20));
            assert!(asks(5.0, PlayState::Paused, false, 3));
            assert!(!asks(5.0, PlayState::Paused, false, 20));
        }
    }

    #[test]
    fn a_still_drawing_before_the_first_line_asks_for_frames_while_it_fades_only() {
        for number in 0..doodles::count() {
            for motion in [true, false] {
                let ctx = with_fonts();
                let mut time = 0.0;
                let mut asks = |now: f64, state: PlayState, frames: u32| {
                    let mut asked = false;
                    for _ in 0..frames {
                        time += 0.05;
                        let mut player = player_with(number, now, None);
                        player.state = state;
                        let lyrics = sung_from(30, "Lanterns over water");
                        // Its first line is written from about 0:29.8 on.
                        let mut view = before_view(&player, lyrics, LyricsWriting::Live);
                        view.motion = motion;
                        asked = drawn_and_asks(&ctx, time, &view).1;
                    }
                    asked
                };
                // Long enough for everything else to settle.
                asks(10.0, PlayState::Playing, 40);
                for now in [1.1, 5.0, 10.0, 28.0] {
                    assert_eq!(asks(now, PlayState::Playing, 3), motion, "{now}");
                }
                for now in [0.5, 0.9, 28.8, 29.3] {
                    assert!(asks(now, PlayState::Playing, 3), "{now} {motion}");
                    assert!(!asks(now, PlayState::Paused, 3), "{now} {motion}");
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_drawing_is_one_on_the_page() {
        for number in 0..doodles::count() {
            let player = player_with(number, 5.0, None);
            let lyrics = sung_from(30, "Lanterns over water");
            let view = before_view(&player, lyrics, LyricsWriting::Ahead);
            let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
            let meshes = doodle(&shapes);
            assert!(meshes.len() > 5);
            for mesh in meshes {
                let at = mesh.calc_bounds().center();
                assert_eq!(Pointed::new(WIDE).click(&view, at), Some(Click::Page));
            }
        }
    }

    /// The shapes on the left and on the right half of a page of this width that belong to a
    /// drawing, where the lyrics are not highlighted.
    fn halves(shapes: &[ClippedShape], width: f32) -> [Vec<&Mesh>; 2] {
        let is_left = |mesh: &&Mesh| mesh.calc_bounds().center().x < width / 2.0;
        let (left, right) = doodle(shapes).into_iter().partition(is_left);
        [left, right]
    }

    /// How much of the ink the strongest line among `meshes` has over the page of a song without
    /// art.
    fn strength(meshes: &[&Mesh]) -> f32 {
        let [page, ink] = [PLAIN_PAPER, INK].map(|c| f32::from(c.r()));
        let vertices = meshes.iter().flat_map(|m| &m.vertices);
        let of = |colour: Color32| {
            let covered = page * f32::from(colour.a()) / 255.0;
            (f32::from(colour.r()) - covered) / (ink - page)
        };
        vertices.map(|v| of(v.color)).fold(0.0, f32::max)
    }

    /// The number of the drawing that `meshes`, all of its shapes without the cover, belong to.
    /// The record's grooves come first and have one middle, and only the whale has stars.
    fn number_of(meshes: &[&Mesh]) -> usize {
        let middle = |mesh: &Mesh| mesh.calc_bounds().center();
        if middle(meshes[0]).distance(middle(meshes[1])) < 5.0 {
            return 0;
        }
        let is_star = |mesh: &&&Mesh| mesh.calc_bounds().size().max_elem() < 25.0;
        if meshes.iter().filter(is_star).count() > 8 {
            2
        } else {
            1
        }
    }

    /// A view as [`before_view`] gives it of a song about which Genius has nothing.
    fn missing_view(player: &PlayerState, lyrics: LyricsState) -> View<'_> {
        View {
            notes_missing: true,
            ..before_view(player, lyrics, LyricsWriting::Ahead)
        }
    }

    /// Lyrics that leave no time for a drawing before them.
    fn at_once() -> LyricsState {
        sung_from(1, "Lanterns over water")
    }

    /// The opacity of the drawings on the left and the right half and of the note.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Shown {
        left: f32,
        right: f32,
        note: Option<f32>,
    }

    /// What shows in frames 0.05 s apart by the clock, the first at `from` seconds into the song
    /// with the drawing of this number, each with a view that `change` has changed. No frame has
    /// two drawings, or a drawing and a note on the right. Genius has `page`, or nothing.
    fn both_by_the_clock(
        ctx: &egui::Context,
        page: Option<&Page>,
        number: usize,
        from: f64,
        frames: u32,
        change: impl Fn(&mut View),
    ) -> Vec<Shown> {
        let start = ctx.input(|i| i.time) + 0.05;
        let frame = |i| {
            let passed = f64::from(i) * 0.05;
            let player = player_with(number, from + passed, Some(200.0));
            let mut view = missing_view(&player, sung_from(30, "Lanterns over water"));
            view.notes = page;
            view.notes_missing = page.is_none();
            change(&mut view);
            let shapes = drawn(ctx, WIDE, start + passed, &view);
            let [left, right] = halves(&shapes, WIDE.x);
            assert!(left.is_empty() || right.is_empty(), "two drawings at {i}");
            assert!(right.is_empty() || note(&shapes).is_none(), "both at {i}");
            Shown {
                left: strength(&left),
                right: strength(&right),
                note: headed(&shapes).map(|(_, shown)| shown),
            }
        };
        (0..frames).map(frame).collect()
    }

    #[test]
    fn drawings_show_in_place_of_missing_notes() {
        let ctx = with_fonts();
        let plain = Lyrics::Plain(vec!["Lanterns over water".into(), "Harbour bells".into()]);
        for number in 0..doodles::count() {
            // Without synced lyrics after a long intro they begin at 0.4 s.
            for (lyrics, enabled) in [
                (at_once(), true),
                (sung_from(6, "Lanterns over water"), true),
                (LyricsState::Found(Arc::new(plain.clone())), true),
                (LyricsState::NotFound, true),
                (sung_from(30, "Lanterns over water"), false),
            ] {
                let displays = [with_fonts(), with_fonts()];
                let at = |now: f64, missing: bool| {
                    let ctx = &displays[usize::from(missing)];
                    let player = player_with(number, now, Some(200.0));
                    let mut view = missing_view(&player, lyrics.clone());
                    view.lyrics_enabled = enabled;
                    view.notes_missing = missing;
                    let shapes = drawn(ctx, WIDE, 0.0, &view);
                    let [left, right] = halves(&shapes, WIDE.x);
                    assert!(left.is_empty(), "{lyrics:?} at {now}");
                    let shown = strength(&right);
                    (shown, (shown > 0.0).then(|| number_of(&right)))
                };
                assert_eq!(at(0.39, true), (0.0, None));
                for (now, turn) in [(3.0, 1), (20.0, 1), (39.0, 1), (43.0, 2), (83.0, 3)] {
                    let (shown, which) = at(now, true);
                    assert!((shown - 0.55).abs() < 0.01, "{shown} at {now}");
                    assert_eq!(which, Some((number + turn) % 3), "{number} at {now}");
                    // Whatever the reason, without the answer there is nothing.
                    assert_eq!(at(now, false), (0.0, None), "{now}");
                }
                assert!((at(39.8, true).0 - 0.275).abs() < 0.02);
            }
            // After the one on the left, which is as strong as ever.
            let mut turned = 0;
            for i in 0..100 {
                let now = 24.0 + f64::from(i) * 0.1;
                let player = player_with(number, now, Some(200.0));
                let view = missing_view(&player, sung_from(30, "Lanterns over water"));
                let shapes = drawn(&ctx, WIDE, 0.0, &view);
                let [left, right] = halves(&shapes, WIDE.x);
                assert!(left.is_empty() || right.is_empty(), "{now}");
                turned += u32::from(left.is_empty() && right.is_empty());
                if i == 0 {
                    assert!(strength(&left) > 0.99);
                }
                if i == 99 {
                    assert_eq!(number_of(&right), (number + 1) % 3);
                    assert!((strength(&right) - 0.55).abs() < 0.01);
                }
            }
            assert!((19..=24).contains(&turned), "{turned} tenths between them");
        }
    }

    #[test]
    fn only_a_page_without_texts_leaves_room_for_drawings() {
        let empty = Page {
            about: vec![],
            notes: vec![],
            ..notes_page(true)
        };
        let about = Page {
            notes: vec![],
            ..notes_page(true)
        };
        // Its notes come later than 0:05, and nothing shows until then.
        let noted = notes_page(false);
        let both = notes_page(true);
        for number in 0..doodles::count() {
            for (page, missing, drawing, printed) in [
                (None, true, true, false),
                (None, false, false, false),
                (Some(&empty), true, true, false),
                (Some(&empty), false, false, false),
                // An answer that has changed since the page was asked for makes no difference.
                (Some(&about), true, false, true),
                (Some(&about), false, false, true),
                (Some(&noted), true, false, false),
                (Some(&noted), false, false, false),
                (Some(&both), true, false, true),
            ] {
                let player = player_with(number, 5.0, Some(200.0));
                let mut view = missing_view(&player, at_once());
                view.notes = page;
                view.notes_missing = missing;
                let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
                let case = format!("{page:?} {missing}");
                assert_eq!(!halves(&shapes, WIDE.x)[1].is_empty(), drawing, "{case}");
                assert_eq!(note(&shapes).is_some(), printed, "{case}");
            }
        }
    }

    #[test]
    fn drawings_in_place_of_notes_need_a_wide_window_and_a_song() {
        for number in 0..doodles::count() {
            let shown = |size: Vec2, state: PlayState, capture: bool| {
                let mut player = player_with(number, 10.0, Some(200.0));
                player.state = state;
                let mut view = missing_view(&player, at_once());
                view.capture = capture;
                !doodle(&drawn(&with_fonts(), size, 0.0, &view)).is_empty()
            };
            for size in [WIDE, Vec2::new(1440.0, 1080.0), Vec2::new(2560.0, 1080.0)] {
                assert!(shown(size, PlayState::Playing, false), "{size}");
                assert!(shown(size, PlayState::Paused, false), "{size}");
                assert!(!shown(size, PlayState::Playing, true), "{size}");
                assert!(!shown(size, PlayState::Stopped, false), "{size}");
            }
            for size in [
                Vec2::new(1290.0, 1080.0),
                Vec2::splat(1080.0),
                Vec2::new(1080.0, 1920.0),
            ] {
                assert!(!shown(size, PlayState::Playing, false), "{size}");
            }
            // One on the page is gone at once in a window that has become narrow.
            let ctx = with_fonts();
            let player = player_with(number, 10.0, Some(200.0));
            let view = missing_view(&player, at_once());
            assert!(!doodle(&drawn(&ctx, WIDE, 0.0, &view)).is_empty());
            let tall = drawn(&ctx, Vec2::new(1080.0, 1920.0), 0.05, &view);
            assert!(doodle(&tall).is_empty());
        }
    }

    #[test]
    fn drawings_in_place_of_notes_change_nothing_else_and_keep_to_their_area() {
        for number in 0..doodles::count() {
            for size in [WIDE, Vec2::new(1440.0, 1080.0), Vec2::new(2560.0, 1080.0)] {
                for card in [1.0, 3.0] {
                    let displays = [with_fonts(), with_fonts(), with_fonts()];
                    for now in [5.0, 38.0, 60.0] {
                        let mut player = player_with(number, now, Some(200.0));
                        player.next = player.current.clone();
                        let mut view = missing_view(&player, at_once());
                        view.lyrics_writing = LyricsWriting::Highlight;
                        view.up_next_size = card;
                        let (up_next, sheet) = laid_out(&displays[0], size, &view);
                        let screen = Rect::from_min_size(Pos2::ZERO, size);
                        let area = notes_area(screen, &sheet, &up_next, &view);
                        let mut with = drawn(&displays[1], size, 0.0, &view);
                        view.notes_missing = false;
                        let without = drawn(&displays[2], size, 0.0, &view);
                        let is_drawing = |s: &ClippedShape| match &s.shape {
                            egui::Shape::Mesh(mesh) => {
                                let bounds = mesh.calc_bounds();
                                bounds.center().x > size.x / 2.0 && area.contains_rect(bounds)
                            }
                            _ => false,
                        };
                        let all = with.len();
                        with.retain(|s| !is_drawing(s));
                        assert!(all > with.len() + 5, "{number} {size} {now}");
                        assert!(with == without, "{number} {size} {card} {now}");
                    }
                }
            }
        }
    }

    #[test]
    fn drawings_in_place_of_notes_follow_the_position_alone() {
        let ctx = with_fonts();
        let at = |ctx: &egui::Context, now: f64, time: f64, motion: bool| {
            let player = player_with(1, now, Some(200.0));
            let mut view = missing_view(&player, at_once());
            view.motion = motion;
            let shapes = drawn(ctx, WIDE, time, &view);
            let meshes = halves(&shapes, WIDE.x)[1].clone();
            meshes.into_iter().cloned().collect::<Vec<_>>()
        };
        // Into both sides of a change, back over it, to the end and past it.
        for (i, now) in [20.0, 39.9, 40.5, 40.8, 39.7, 90.0, 199.5, 250.0, 5.0, 5.0]
            .into_iter()
            .enumerate()
        {
            let seen = at(&ctx, now, i as f64 * 0.05, true);
            assert!(seen == at(&with_fonts(), now, 0.0, true), "{now}");
            assert_eq!(seen.is_empty(), now == 250.0, "{now}");
        }
        // Without motion one picture stays through the times of the changes.
        let ctx = with_fonts();
        let rest = at(&ctx, 5.0, 0.0, false);
        assert!(!rest.is_empty());
        for (i, now) in [5.1, 39.9, 40.5, 100.0, 198.0].into_iter().enumerate() {
            assert!(at(&ctx, now, 1.0 + i as f64, false) == rest, "{now}");
        }
        let half = at(&with_fonts(), 0.7, 0.0, false);
        assert!((strength(&half.iter().collect::<Vec<_>>()) - 0.275).abs() < 0.02);
    }

    #[test]
    fn an_answer_that_arrives_late_fades_in_the_drawing_whose_turn_it_is() {
        for number in 0..doodles::count() {
            for (now, turn) in [(20.0, 1), (60.0, 2)] {
                let ctx = with_fonts();
                let change = |missing: bool| {
                    move |view: &mut View| {
                        view.lyrics = at_once();
                        view.notes_missing = missing;
                    }
                };
                let before = both_by_the_clock(&ctx, None, number, now, 10, change(false));
                assert!(before.iter().all(|s| s.right == 0.0));
                let after = both_by_the_clock(&ctx, None, number, now + 0.5, 20, change(true));
                let seen: Vec<f32> = after.iter().map(|s| s.right).collect();
                assert_eq!(seen[0], 0.0);
                assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
                assert!((seen[6] - 0.275).abs() < 0.03, "{seen:?}");
                assert!((seen[13] - 0.55).abs() < 0.01, "{seen:?}");
                let player = player_with(number, now + 2.0, Some(200.0));
                let view = missing_view(&player, at_once());
                let time = ctx.input(|i| i.time) + 0.05;
                let shapes = drawn(&ctx, WIDE, time, &view);
                assert_eq!(number_of(&halves(&shapes, WIDE.x)[1]), (number + turn) % 3);
            }
        }
    }

    #[test]
    fn a_drawing_and_a_note_change_places_one_after_the_other() {
        let page = notes_page(true);
        for number in 0..doodles::count() {
            // Also in the middle of a change of turns.
            for now in [50.0, 39.6] {
                let ctx = with_fonts();
                let lyrics = |view: &mut View| view.lyrics = at_once();
                let before = both_by_the_clock(&ctx, None, number, now - 2.0, 40, lyrics);
                assert!(before.iter().all(|s| s.note.is_none()));
                assert!(before[0].right > 0.54);
                // Texts arrive: the drawing goes, and the note comes after it.
                let found = both_by_the_clock(&ctx, Some(&page), number, now, 30, lyrics);
                let come = found.iter().position(|s| s.note.is_some()).expect("note");
                assert!((7..=8).contains(&come), "{found:?}");
                let (going, coming) = found.split_at(come);
                assert!(going.windows(2).all(|w| w[0].right >= w[1].right));
                assert!(going[3].right > 0.0, "{going:?}");
                assert!(coming.iter().all(|s| s.right == 0.0));
                let notes: Vec<f32> = coming.iter().filter_map(|s| s.note).collect();
                assert_eq!((notes.len(), notes[0]), (coming.len(), 0.0));
                assert!(notes.windows(2).all(|w| w[0] <= w[1]), "{notes:?}");
                assert!(
                    (0.2..0.8).contains(&notes[6]) && notes[14] == 1.0,
                    "{notes:?}"
                );
                // They are gone again, and the drawing comes.
                let gone = both_by_the_clock(&ctx, None, number, now + 5.0, 20, lyrics);
                assert!(gone.iter().all(|s| s.note.is_none()));
                assert_eq!(gone[0].right, 0.0);
                assert!(gone.windows(2).all(|w| w[0].right <= w[1].right));
                assert!((gone[6].right - 0.275).abs() < 0.03, "{gone:?}");
                assert!(gone[13].right > 0.54, "{gone:?}");
            }
        }
    }

    #[test]
    fn a_paused_song_changes_from_a_drawing_to_a_note() {
        let page = notes_page(true);
        let ctx = with_fonts();
        let player = player_with(1, 5.0, Some(200.0));
        let mut time = 0.0;
        let mut frame = |found: bool| {
            time += 0.05;
            let mut view = missing_view(&player, at_once());
            if found {
                view.notes = Some(&page);
                view.notes_missing = false;
            }
            let (shapes, asks) = drawn_and_asks(&ctx, time, &view);
            let right = !halves(&shapes, WIDE.x)[1].is_empty();
            assert!(!right || note(&shapes).is_none());
            (right, headed(&shapes).map(|h| h.1), asks)
        };
        let settled = (0..40).map(|_| frame(false)).last().expect("frame");
        assert_eq!(settled, (true, None, false));
        // Every frame on the way asks for the next one, and the last one does not.
        for i in 0..40 {
            let (_, note, asks) = frame(true);
            assert!(asks || note == Some(1.0), "frame {i}");
        }
        assert_eq!(frame(true), (false, Some(1.0), false));
    }

    #[test]
    fn switching_lyrics_in_the_intro_never_shows_two_drawings() {
        for number in 0..doodles::count() {
            // Without lyrics Genius may have to build the page for them first.
            for known in [true, false] {
                let ctx = with_fonts();
                let off = |view: &mut View| view.lyrics_enabled = false;
                let first = both_by_the_clock(&ctx, None, number, 8.0, 3, |_| {});
                assert!(first[2].left > 0.99 && first[2].right == 0.0);
                if !known {
                    let waiting = both_by_the_clock(&ctx, None, number, 8.15, 2, |view| {
                        view.lyrics_enabled = false;
                        view.notes_missing = false;
                    });
                    assert!(waiting[1].left > 0.0);
                }
                let seen = both_by_the_clock(&ctx, None, number, 8.25, 30, off);
                let come = seen.iter().position(|s| s.right > 0.0).expect("drawing");
                assert!((5..=10).contains(&come), "{seen:?}");
                assert!(seen[0].left > 0.0 && seen[come - 1].left == 0.0);
                assert!(seen.windows(2).all(|w| w[0].left >= w[1].left));
                assert!(seen[come..].windows(2).all(|w| w[0].right <= w[1].right));
                assert!((seen[29].right - 0.55).abs() < 0.01, "{seen:?}");
                // And back.
                let seen = both_by_the_clock(&ctx, None, number, 10.0, 30, |_| {});
                let come = seen.iter().position(|s| s.left > 0.0).expect("drawing");
                assert!((7..=11).contains(&come), "{seen:?}");
                assert!(seen[0].right > 0.5 && seen[come - 1].right == 0.0);
                assert!(seen[come..].windows(2).all(|w| w[0].left <= w[1].left));
                assert!(seen[29].left > 0.99 && seen[29].right == 0.0, "{seen:?}");
                // Switched on again at once, the one that was going comes back.
                both_by_the_clock(&ctx, None, number, 12.0, 3, off);
                let back = both_by_the_clock(&ctx, None, number, 12.15, 14, |_| {});
                assert!(back.iter().all(|s| s.right == 0.0 && s.left > 0.0));
                assert!(back[13].left > 0.99, "{back:?}");
            }
        }
    }

    #[test]
    fn a_change_to_a_song_that_is_waited_for_takes_the_drawing_away_at_once() {
        for number in 0..doodles::count() {
            let ctx = with_fonts();
            let shown = both_by_the_clock(&ctx, None, number, 60.0, 3, |_| {});
            assert!(shown[2].right > 0.54);
            let next = player_with((number + 1) % doodles::count(), 0.0, Some(100.0));
            let mut view = missing_view(&next, LyricsState::Loading);
            view.notes_missing = false;
            let time = ctx.input(|i| i.time) + 0.05;
            assert!(doodle(&drawn(&ctx, WIDE, time, &view)).is_empty());
        }
    }

    /// The shapes of a frame drawn `time` seconds after the start, and whether it asks for the
    /// next one at once.
    fn drawn_and_asks(ctx: &egui::Context, time: f64, view: &View) -> (Vec<ClippedShape>, bool) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WIDE)),
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| draw(ui, view));
        });
        output.textures_delta.clear();
        let root = &output.viewport_output[&egui::ViewportId::ROOT];
        (output.shapes, root.repaint_delay.is_zero())
    }

    #[test]
    fn a_drawing_in_place_of_notes_asks_for_frames_around_a_change_only() {
        for number in 0..doodles::count() {
            for motion in [true, false] {
                let ctx = with_fonts();
                let mut time = 0.0;
                let mut asks = |now: f64, state: PlayState, missing: bool, frames: u32| {
                    let mut asked = false;
                    for _ in 0..frames {
                        time += 0.05;
                        let mut player = player_with(number, now, Some(200.0));
                        player.state = state;
                        let mut view = missing_view(&player, LyricsState::NotFound);
                        view.motion = motion;
                        view.notes_missing = missing;
                        asked = drawn_and_asks(&ctx, time, &view).1;
                    }
                    asked
                };
                let playing = PlayState::Playing;
                // Long enough for everything else to settle. The title is written by then.
                asks(20.0, playing, true, 40);
                for now in [20.0, 39.0, 41.6, 60.0, 78.9] {
                    assert!(!asks(now, playing, true, 3), "{now}");
                }
                for now in [39.5, 40.2, 40.6, 41.2, 79.5] {
                    assert_eq!(asks(now, playing, true, 3), motion, "{now}");
                    assert!(!asks(now, PlayState::Paused, true, 3), "{now}");
                }
                assert!(asks(199.5, playing, true, 3));
                // A fade by the clock runs to its end also while paused.
                for state in [playing, PlayState::Paused] {
                    assert!(!asks(20.0, state, true, 3));
                    assert!(asks(20.0, state, false, 3));
                    assert!(!asks(20.0, state, false, 20));
                    assert!(asks(20.0, state, true, 3));
                    assert!(!asks(20.0, state, true, 20));
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_drawing_in_place_of_notes_pauses() {
        for number in 0..doodles::count() {
            let player = player_with(number, 20.0, Some(200.0));
            let view = missing_view(&player, at_once());
            let shapes = drawn(&with_fonts(), WIDE, 0.0, &view);
            let [_, meshes] = halves(&shapes, WIDE.x);
            assert!(meshes.len() > 5);
            let mut window = Pointed::new(WIDE);
            for mesh in meshes.into_iter().step_by(3) {
                let at = mesh.calc_bounds().center();
                assert_eq!(window.click(&view, at), Some(Click::Page));
            }
        }
    }

    const ADDRESS: &str = "https://genius.com/Artist-title-lyrics";

    /// [`notes_page`] with an About text and the address of the song's page.
    fn linked_page() -> Page {
        Page {
            url: Some(ADDRESS.into()),
            ..notes_page(true)
        }
    }

    /// A window that shows the layout, with a pointer.
    struct Pointed {
        ctx: egui::Context,
        size: Vec2,
        time: f64,
        /// Covers the layout like the panels do.
        covered: bool,
    }

    /// What a frame gave.
    struct Frame<'a> {
        click: Option<Click<'a>>,
        shapes: Vec<ClippedShape>,
        cursor: egui::CursorIcon,
    }

    impl Pointed {
        fn new(size: Vec2) -> Self {
            Self {
                ctx: with_fonts(),
                size,
                time: 0.0,
                covered: false,
            }
        }

        fn frame<'a>(&mut self, view: &View<'a>, events: Vec<egui::Event>) -> Frame<'a> {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut click = None;
            let mut output = self.ctx.run_ui(input, |ui| {
                click = egui::CentralPanel::no_frame()
                    .show(ui, |ui| draw_page(ui, view))
                    .inner;
                if self.covered {
                    egui::Modal::new(Id::unique("panel")).show(ui.ctx(), |ui| ui.label("Panel"));
                }
            });
            output.textures_delta.clear();
            Frame {
                click,
                shapes: output.shapes,
                cursor: output.platform_output.cursor_icon,
            }
        }

        /// Moves the pointer to `pos` and returns the frame after it has got there.
        fn hover<'a>(&mut self, view: &View<'a>, pos: Pos2) -> Frame<'a> {
            self.frame(view, vec![egui::Event::PointerMoved(pos)]);
            self.frame(view, vec![])
        }

        /// Clicks at `pos`, and returns what that was on. No other frame reports a click.
        fn click<'a>(&mut self, view: &View<'a>, pos: Pos2) -> Option<Click<'a>> {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            assert_eq!(self.hover(view, pos).click, None);
            assert_eq!(self.frame(view, vec![button(true)]).click, None);
            let click = self.frame(view, vec![button(false)]).click;
            assert_eq!(self.frame(view, vec![]).click, None);
            click
        }
    }

    /// The places of the text and the credit of the note among `shapes`.
    fn text_and_credit(shapes: &[ClippedShape]) -> [Rect; 2] {
        let [_, text, credit] = note(shapes).expect("note");
        [text, credit].map(|t| Rect::from_min_size(t.pos, t.galley.size()))
    }

    #[test]
    fn a_click_on_the_credit_gives_the_address_and_no_pause() {
        let page = linked_page();
        // The About text, an annotation, and one that is fading in.
        for now in [5.0, 25.0, 20.3] {
            let player = player_at(now, None);
            let view = notes_view(&player, &page);
            let mut window = Pointed::new(WIDE);
            let [text, credit] = text_and_credit(&window.frame(&view, vec![]).shapes);
            for pos in [
                credit.center(),
                credit.left_center() - Vec2::new(5.0, 0.0),
                credit.right_center() + Vec2::new(5.0, 0.0),
            ] {
                let click = window.click(&view, pos);
                assert_eq!(click, Some(Click::Credit(ADDRESS)), "{pos} at {now}");
            }
            for pos in [
                credit.left_center() - Vec2::new(30.0, 0.0),
                credit.right_center() + Vec2::new(30.0, 0.0),
                credit.center_bottom() + Vec2::new(0.0, 30.0),
                Pos2::new(credit.center().x, text.bottom() - 2.0),
                text.center(),
                Pos2::new(300.0, 600.0),
            ] {
                let click = window.click(&view, pos);
                assert_eq!(click, Some(Click::Page), "{pos} at {now}");
            }
        }
    }

    #[test]
    fn the_credit_is_large_enough_to_click_and_clear_of_the_text() {
        let page = linked_page();
        let player = player_at(25.0, None);
        for size in [
            Vec2::new(640.0, 360.0),
            Vec2::new(1366.0, 768.0),
            WIDE,
            Vec2::new(3840.0, 2160.0),
        ] {
            let view = notes_view(&player, &page);
            let mut window = Pointed::new(size);
            let [text, credit] = text_and_credit(&window.frame(&view, vec![]).shapes);
            let id = Id::unique("handwritten-credit").with(page.id);
            let area = window.ctx.read_response(id).expect("credit").rect;
            assert!(area.width() >= 60.0 && area.height() >= 32.0, "{area}");
            assert!(
                area.width() <= (credit.width() + size.y * 0.1).max(60.0),
                "{area}"
            );
            assert!(area.contains_rect(credit), "{area} {credit}");
            assert!(area.top() >= text.bottom(), "{area} {text}");
        }
    }

    #[test]
    fn there_is_nothing_to_click_without_a_credit_or_an_address() {
        let (linked, bare) = (linked_page(), notes_page(true));
        let player = player_at(25.0, None);
        let place = |now: f64| {
            let player = player_at(now, None);
            let shapes = drawn(&with_fonts(), WIDE, 0.0, &notes_view(&player, &linked));
            text_and_credit(&shapes)[1].center()
        };
        let pos = place(25.0);
        let click = |view: &View| {
            let mut window = Pointed::new(WIDE);
            let cursor = window.hover(view, pos).cursor;
            assert_eq!(cursor, egui::CursorIcon::Default);
            window.click(view, pos) == Some(Click::Page)
        };
        assert!(click(&notes_view(&player, &bare)));
        let mut without = notes_view(&player, &linked);
        without.notes = None;
        assert!(click(&without));
        let mut clip = notes_view(&player, &linked);
        clip.capture = true;
        assert_eq!(Pointed::new(WIDE).click(&clip, pos), None);

        // The first instant of a note, when nothing of it can be seen.
        let start = player_at(20.0, None);
        let view = notes_view(&start, &linked);
        let mut window = Pointed::new(WIDE);
        let frame = window.hover(&view, place(20.0));
        let [.., credit] = note(&frame.shapes).expect("note");
        assert_eq!(credit.opacity_factor, 0.0);
        assert_eq!(frame.cursor, egui::CursorIcon::Default);
        assert_eq!(window.click(&view, place(20.0)), Some(Click::Page));
    }

    #[test]
    fn the_credit_of_a_clip_has_no_area_for_the_pointer() {
        let page = linked_page();
        let id = Id::unique("handwritten-credit").with(page.id);
        for now in [5.0, 25.0, 20.3] {
            let player = player_at(now, None);
            let mut view = notes_view(&player, &page);
            let mut window = Pointed::new(WIDE);
            let display = window.frame(&view, vec![]).shapes;
            assert!(window.ctx.read_response(id).is_some());

            view.capture = true;
            let mut clip = Pointed::new(WIDE);
            let away = clip.hover(&view, Pos2::new(300.0, 600.0)).shapes;
            let printed = |shapes: &[ClippedShape]| {
                let texts = note(shapes).expect("note");
                texts.map(|t| (t.galley.text().to_owned(), t.pos, t.opacity_factor))
            };
            assert_eq!(printed(&away), printed(&display), "at {now}");
            let pos = text_and_credit(&away)[1].center();
            let over = clip.hover(&view, pos);
            assert!(clip.ctx.read_response(id).is_none());
            assert_eq!(over.cursor, egui::CursorIcon::Default);
            assert!(over.shapes == away, "at {now}");
            assert_eq!(clip.click(&view, pos), None);
        }
    }

    #[test]
    fn a_panel_over_the_page_takes_the_clicks() {
        let page = linked_page();
        let player = player_at(25.0, None);
        let view = notes_view(&player, &page);
        let mut window = Pointed::new(WIDE);
        let pos = text_and_credit(&window.frame(&view, vec![]).shapes)[1].center();
        window.covered = true;
        window.frame(&view, vec![]);
        assert_eq!(window.click(&view, pos), None);
        assert_ne!(
            window.hover(&view, pos).cursor,
            egui::CursorIcon::PointingHand
        );
    }

    #[test]
    fn keys_do_not_reach_the_credit() {
        let page = linked_page();
        let player = player_at(25.0, None);
        let view = notes_view(&player, &page);
        let mut window = Pointed::new(WIDE);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..4 {
            window.frame(&view, vec![key(egui::Key::Tab)]);
            for press in [egui::Key::Space, egui::Key::Enter] {
                let click = window.frame(&view, vec![key(press)]).click;
                assert!(!matches!(click, Some(Click::Credit(_))), "{press:?}");
            }
        }
    }

    #[test]
    fn the_pointer_changes_only_the_credit() {
        let (linked, bare) = (linked_page(), notes_page(true));
        for now in [5.0, 25.0, 20.3] {
            let player = player_at(now, None);
            let view = notes_view(&player, &linked);
            let mut window = Pointed::new(WIDE);
            let away = window.hover(&view, Pos2::new(300.0, 600.0));
            assert_eq!(away.cursor, egui::CursorIcon::Default);
            // An address alone changes nothing that is seen.
            let mut other = Pointed::new(WIDE);
            let plain = other.hover(&notes_view(&player, &bare), Pos2::new(300.0, 600.0));
            assert!(away.shapes == plain.shapes, "at {now}");

            let place = text_and_credit(&away.shapes)[1].center();
            let over = window.hover(&view, place);
            assert_eq!(over.cursor, egui::CursorIcon::PointingHand);
            assert_eq!(over.shapes.len(), away.shapes.len());
            let changed: Vec<_> = away
                .shapes
                .iter()
                .zip(&over.shapes)
                .filter(|(a, b)| a != b)
                .collect();
            let [(before, after)] = changed[..] else {
                panic!("{} shapes changed at {now}", changed.len());
            };
            let [_, text, _] = note(&over.shapes).expect("note");
            let (before, after) = (text_in(before, BOOK), text_in(after, BOOK));
            let (before, after) = (before.expect("credit"), after.expect("credit"));
            assert_eq!(after.galley.text(), "Genius");
            assert_eq!(after.pos, before.pos);
            assert!((after.opacity_factor - text.opacity_factor).abs() < 1e-6);
            assert!(before.opacity_factor < text.opacity_factor * 0.7);

            let gone = window.hover(&view, Pos2::new(300.0, 600.0));
            assert!(gone.shapes == away.shapes, "at {now}");
        }
    }

    /// The names and opacities of the signatures, those that cannot be seen left out.
    fn names(signed: &[Signed]) -> Vec<(&str, f32)> {
        let seen = signed.iter().filter(|(_, alpha, ..)| *alpha > 0.0);
        seen.map(|(name, alpha, ..)| (name.as_str(), *alpha))
            .collect()
    }

    #[test]
    fn the_performer_of_the_line_signs_the_page() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        for capture in [false, true] {
            // Back and forth: only the position counts.
            for (now, name) in [
                (0.0, "Artist"),
                (9.4, "Artist"),
                (15.0, "Ana"),
                (25.0, "Ana"),
                (35.0, "Bo"),
                (45.0, "Artist"),
                (55.0, "Artist"),
                (65.0, "Bo"),
                (15.0, "Ana"),
                (5.0, "Artist"),
            ] {
                let signed = signed(now, &lyrics, Some(&singers), capture);
                assert_eq!(names(&signed), [(name, 1.0)], "at {now}");
            }
        }
    }

    /// A name that does not fit on the page at the smallest size.
    const TOO_LONG: &str =
        "Marigold Fennimore and the Lanterns with Wilhelmina Montgomery and the Swimmers";

    /// The signatures of [`painted`] with the view as `change` leaves it.
    fn signatures(
        ctx: &egui::Context,
        now: f64,
        (lyrics, singers): (&Lyrics, &Singers),
        change: impl Fn(&mut View),
    ) -> Vec<TextShape> {
        let player = player_at(now, None);
        let mut view = View {
            lyrics: LyricsState::Found(Arc::new(lyrics.clone())),
            singers: Some(singers),
            now: Default::default(),
            ..test_view(&player)
        };
        change(&mut view);
        let shapes = drawn(ctx, Vec2::new(1840.0, 1000.0), 0.0, &view);
        let signed = shapes.into_iter().filter_map(|s| match s.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("~ ") => Some(text),
            _ => None,
        });
        signed.filter(|text| text.opacity_factor > 0.0).collect()
    }

    /// The only one of them at `now`, with motion.
    fn signature_at(ctx: &egui::Context, now: f64, song: (&Lyrics, &Singers)) -> Option<TextShape> {
        let mut all = signatures(ctx, now, song, |_| ());
        assert!(all.len() <= 1, "{} names at {now}", all.len());
        all.pop()
    }

    /// How much of the ink of each letter of a signature shows, spaces left out.
    fn letters(text: &TextShape) -> Vec<f32> {
        let row = &text.galley.rows[0].row;
        let vertices = &row.visuals.mesh.vertices;
        let starts: Vec<_> = row
            .glyphs
            .iter()
            .filter(|g| !g.uv_rect.is_nothing())
            .map(|g| g.first_vertex as usize)
            .collect();
        let ends = starts.iter().skip(1).copied().chain([vertices.len()]);
        let ink = |(start, end): (&usize, usize)| {
            let ink: f32 = vertices[*start..end]
                .iter()
                .map(|v| v.color.a() as f32)
                .sum();
            ink / (end - start).max(1) as f32 / 255.0
        };
        starts.iter().zip(ends).map(ink).collect()
    }

    /// Checks that a name is written from `from` on, letter by letter and in its place, and is
    /// as it stays after `seconds` but not at half that time.
    fn check_writing(ctx: &egui::Context, song: (&Lyrics, &Singers), from: f64, seconds: f64) {
        assert!(signature_at(ctx, from, song).is_none());
        let rest = signature_at(ctx, from + 5.0, song).expect("whole name");
        let whole = letters(&rest);
        let mut last = vec![0.0; whole.len()];
        let frames = (seconds * 60.0).ceil() as usize;
        for i in 1..frames {
            let Some(text) = signature_at(ctx, from + i as f64 / 60.0, song) else {
                assert_eq!(i, 1);
                continue;
            };
            assert_eq!(text.pos, rest.pos);
            assert_eq!(text.galley.text(), rest.galley.text());
            assert_eq!(text.opacity_factor, rest.opacity_factor);
            let ink = letters(&text);
            // Only letters past the page's edge, which never show, may be missing.
            assert!(whole[ink.len()..].iter().all(|w| *w == 0.0), "{whole:?}");
            for (k, now) in ink.iter().enumerate() {
                assert!(*now >= last[k] - 0.01, "letter {k} shrinks in frame {i}");
                assert!(*now <= whole[k] + 0.01, "letter {k} in frame {i}");
                assert!(now - last[k] < 0.75, "letter {k} jumps in frame {i}");
                // Nothing shows until most of the letter two before it does.
                let before = k
                    .checked_sub(2)
                    .map_or(1.0, |b| ink[b] / whole[b].max(0.01));
                assert!(*now < 0.02 || before > 0.5, "{k} in frame {i}: {ink:?}");
            }
            if i == frames / 2 {
                assert!(ink != whole);
            }
            last[..ink.len()].copy_from_slice(&ink);
        }
        for (k, (last, whole)) in last.iter().zip(&whole).enumerate() {
            assert!(whole - last < 0.35, "letter {k} jumps at the end");
        }
        assert!(signature_at(ctx, from + seconds, song) == Some(rest));
    }

    /// Seconds the pen takes for a name at its usual pace.
    fn pen_seconds(ctx: &egui::Context, name: &str) -> f64 {
        let mut seconds = 0.0;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let row = [lay_out(ui.painter(), &format!("~ {name}"), 50.0)];
            seconds = f64::from(strokes(&row)) / PEN_SPEED;
        });
        output.textures_delta.clear();
        seconds
    }

    #[test]
    fn the_old_name_fades_out_before_the_new_one_is_written() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let (ctx, song) = (with_fonts(), (&lyrics, &singers));
        let whole = signature_at(&ctx, 25.0, song).expect("signature");
        assert_eq!(whole.galley.text(), "~ Ana");
        assert!(signature_at(&ctx, 30.0 - SIGNATURE_LEAVES, song).as_ref() == Some(&whole));
        let mut last = QUIET_ALPHA;
        for i in 1..30 {
            let now = 30.0 - SIGNATURE_LEAVES + f64::from(i) / 60.0;
            let text = signature_at(&ctx, now, song).expect("fading name");
            assert!(text.opacity_factor < last, "frame {i}");
            last = text.opacity_factor;
            assert!(text.galley == whole.galley && text.pos == whole.pos);
        }
        assert!(last < 0.01, "{last}");
        assert!(signature_at(&ctx, 30.0, song).is_none());
        let new = signature_at(&ctx, 30.1, song).expect("new name");
        assert_eq!(new.galley.text(), "~ Bo");
        // The next line has the same performer.
        for now in [19.75, 19.99, 20.0, 20.1, 20.5] {
            assert!(
                signature_at(&ctx, now, song).as_ref() == Some(&whole),
                "{now}"
            );
        }
    }

    #[test]
    fn names_are_written_letter_by_letter_in_their_place() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let ctx = with_fonts();
        let shrunk = "Ana Wilhelmina Montgomery & The Swimmers";
        for name in ["Bo", shrunk, TOO_LONG] {
            let singers = performed(&lyrics, &["Ana", "Ana", name, "", "Ana"]);
            let seconds = pen_seconds(&ctx, name).min(SIGNATURE_WRITING);
            assert_eq!(seconds < SIGNATURE_WRITING, name == "Bo", "{seconds}");
            check_writing(&ctx, (&lyrics, &singers), 30.0, seconds);
        }
    }

    #[test]
    fn a_name_too_long_for_the_page_is_written_up_to_its_edge() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &["Ana", "Ana", TOO_LONG, "", "Ana"]);
        let ctx = with_fonts();
        let ink = |now| letters(&signature_at(&ctx, now, (&lyrics, &singers)).expect("name"));
        let whole = ink(35.0);
        let shown = whole.iter().filter(|w| **w > 0.0).count();
        assert!(shown < whole.len());
        // The pen is still on the letters that show shortly before its time is over.
        let late = ink(30.0 + SIGNATURE_WRITING * 0.9);
        assert!(late[shown - 1] == 0.0 && whole[shown - 1] > 0.0);
        assert!(late[shown / 2] == whole[shown / 2]);
    }

    #[test]
    fn a_change_of_names_depends_on_the_position_only() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let (ctx, song) = (with_fonts(), (&lyrics, &singers));
        for now in [30.2, 29.8, 40.3, 30.2, 5.0, 29.6, 30.05, 29.8] {
            let seen = |ctx: &egui::Context| {
                let text = signature_at(ctx, now, song).expect("name");
                let name = text.galley.text().to_owned();
                (name, text.pos, text.opacity_factor, letters(&text))
            };
            assert_eq!(seen(&ctx), seen(&with_fonts()), "at {now}");
        }
    }

    #[test]
    fn exported_frames_sign_like_the_display() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let (ctx, song) = (with_fonts(), (&lyrics, &singers));
        for motion in [true, false] {
            for now in [0.0, 25.0, 29.7, 30.0, 30.1, 30.3, 35.0] {
                let [display, clip] = [false, true].map(|capture| {
                    signatures(&ctx, now, song, |view| {
                        view.capture = capture;
                        view.motion = motion;
                    })
                });
                assert!(display == clip, "{now}");
            }
        }
    }

    #[test]
    fn names_fade_into_each_other_without_motion() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let ctx = with_fonts();
        let at = |now| {
            let all = signatures(&ctx, now, (&lyrics, &singers), |view| view.motion = false);
            for text in &all {
                assert!(letters(text).iter().all(|ink| *ink == 1.0), "part at {now}");
            }
            let name = |t: &TextShape| (t.galley.text().to_owned(), t.opacity_factor / QUIET_ALPHA);
            all.iter().map(name).collect::<Vec<_>>()
        };
        let whole = |name: &str| vec![(format!("~ {name}"), 1.0)];
        for now in [29.6, 29.999, 30.0] {
            assert_eq!(at(now), whole("Ana"), "at {now}");
        }
        let halfway = at(30.0 + SIGNATURE_FADE / 2.0);
        assert_eq!(halfway.len(), 2);
        assert!(halfway[0].0 == "~ Ana" && halfway[1].0 == "~ Bo");
        assert!(
            halfway.iter().all(|n| (n.1 - 0.5).abs() < 1e-3),
            "{halfway:?}"
        );
        assert_eq!(at(30.0 + SIGNATURE_FADE), whole("Bo"));
        for now in [20.0, 20.0 + SIGNATURE_FADE / 2.0] {
            assert_eq!(at(now), whole("Ana"), "at {now}");
        }
    }

    #[test]
    fn nothing_moves_at_the_start_of_the_song() {
        let ctx = with_fonts();
        let from_zero = SUNG.replace("00:10.00", "00:00.00");
        for (source, name) in [(SUNG, "~ Artist"), (&from_zero, "~ Ana")] {
            let lyrics = encore::lyrics::lrc::parse_lrc(source);
            let singers = performed(&lyrics, &TURNS);
            for motion in [true, false] {
                let at = |now| {
                    let mut all =
                        signatures(&ctx, now, (&lyrics, &singers), |view| view.motion = motion);
                    assert_eq!(all.len(), 1);
                    all.remove(0)
                };
                let rest = at(5.0);
                assert_eq!(rest.galley.text(), name);
                assert_eq!(rest.opacity_factor, QUIET_ALPHA);
                for now in [0.0, 0.05, 0.2, 1.0] {
                    assert!(at(now) == rest, "{name} at {now}");
                }
            }
        }
    }

    #[test]
    fn frames_are_asked_for_while_a_name_changes_only() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let ctx = with_fonts();
        let written = 30.0 + pen_seconds(&ctx, "Bo");
        let asks = |now: f64, state: PlayState, motion: bool| {
            let mut player = player_at(now, None);
            player.state = state;
            let view = View {
                singers: Some(&singers),
                motion,
                ..test_view(&player)
            };
            // What the frame before asked for is answered first.
            let mut asked = false;
            for _ in 0..3 {
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1840.0, 1000.0));
                    let up_next = UpNext::new(ui, screen, &view);
                    let sheet = Sheet::new(ui.painter(), screen, &up_next, &view);
                    sign(ui.painter(), &sheet, &view, &lyrics, "Artist", 1.0);
                });
                output.textures_delta.clear();
                let root = &output.viewport_output[&egui::ViewportId::ROOT];
                asked = root.repaint_delay.is_zero();
            }
            asked
        };
        for (now, moving, still) in [
            (0.0, false, false),
            (20.1, false, false),
            (29.45, false, false),
            (29.55, true, false),
            (29.95, true, false),
            (30.0, true, true),
            (30.3, true, true),
            (30.36, true, false),
            (written - 0.02, true, false),
            (written + 0.01, false, false),
            (35.0, false, false),
        ] {
            assert_eq!(asks(now, PlayState::Playing, true), moving, "at {now}");
            assert_eq!(
                asks(now, PlayState::Playing, false),
                still,
                "still at {now}"
            );
            assert!(!asks(now, PlayState::Paused, true), "paused at {now}");
        }
    }

    #[test]
    fn other_performers_of_the_same_lyrics_sign_at_once() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let ctx = with_fonts();
        let name = |singers: &Singers| {
            let text = signature_at(&ctx, 25.0, (&lyrics, singers)).expect("a name");
            text.galley.text().to_owned()
        };
        let singers = performed(&lyrics, &TURNS);
        assert_eq!(name(&singers), "~ Ana");
        assert_eq!(
            name(&performed(&lyrics, &["Ana", "Cy", "Bo", "", "Bo"])),
            "~ Cy"
        );
        assert_eq!(name(&singers), "~ Ana");
    }

    #[test]
    fn a_performer_named_like_the_artist_does_not_change() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &["Artist", "", "Artist", "Bo", "Bo"]);
        let signatures = Signatures::new(&singers, &lyrics, "Artist");
        assert_eq!(
            signatures.0,
            [
                (f64::NEG_INFINITY, "Artist".to_owned()),
                (40.0, "Bo".to_owned())
            ]
        );
    }

    #[test]
    fn names_that_change_fast_are_each_whole_for_a_moment() {
        let ctx = with_fonts();
        let long = "Marigold Fennimore and the Lanterns";
        for gap in [1.0, 0.1] {
            let at = |i: usize| 10.0 + i as f64 * gap;
            let source: String = ["Lanterns over water", "Harbour bells ring", "Boats go by"]
                .iter()
                .enumerate()
                .map(|(i, text)| format!("[00:{:05.2}]{text}\n", at(i)))
                .collect();
            let lyrics = encore::lyrics::lrc::parse_lrc(&source);
            let singers = performed(&lyrics, &["Ana", long, "Cy"]);
            let song = (&lyrics, &singers);
            for (i, name) in [(0, "Ana"), (1, long)] {
                let whole = signature_at(&ctx, at(i) + gap * 0.65, song).expect("whole name");
                assert_eq!(whole.galley.text(), format!("~ {name}"));
                assert_eq!(whole.opacity_factor, QUIET_ALPHA);
                assert!(letters(&whole).iter().all(|ink| *ink == 1.0));
                let leaving = signature_at(&ctx, at(i) + gap * 0.9, song).expect("fading name");
                assert!(leaving.opacity_factor < QUIET_ALPHA);
            }
            let part = signature_at(&ctx, at(1) + gap * 0.3, song).expect("part of a name");
            assert!(letters(&part).iter().any(|ink| *ink < 1.0));
            for i in 0..3 {
                assert!(signature_at(&ctx, at(i), song).is_none());
            }
        }
    }

    #[test]
    fn of_lines_that_start_together_the_last_one_signs() {
        let lyrics = encore::lyrics::lrc::parse_lrc(
            "[00:10.00]Lanterns over water\n[00:20.00]Paper boats go sailing\n\
             [00:20.00]Nobody remembers\n",
        );
        let singers = performed(&lyrics, &["Bo", "Ana", "Cy"]);
        let signatures = Signatures::new(&singers, &lyrics, "Artist");
        let turn = Turn {
            name: "Cy",
            from: 20.0,
            until: f64::INFINITY,
            before: Some("Bo"),
        };
        assert_eq!(signatures.at(20.0), turn);
        assert_eq!(signatures.at(19.9).name, "Bo");
    }

    #[test]
    fn the_artist_signs_without_performers_of_these_lyrics() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let singers = performed(&lyrics, &TURNS);
        let other = encore::lyrics::lrc::parse_lrc(&SUNG.replace("island", "mainland"));
        let texts = singers::sung(&lyrics)
            .iter()
            .map(|l| l.1.to_owned())
            .collect();
        let plain = Lyrics::Plain(texts);
        for lyrics in [&other, &plain] {
            let without = painted(15.0, lyrics, None, false);
            assert!(painted(15.0, lyrics, Some(&singers), false) == without);
            assert_eq!(
                names(&signed(15.0, lyrics, Some(&singers), false)),
                [("Artist", 1.0)]
            );
        }
        assert_eq!(
            names(&signed(15.0, &lyrics, None, false)),
            [("Artist", 1.0)]
        );
    }

    #[test]
    fn a_long_name_shrinks_and_keeps_to_the_left_half() {
        let lyrics = encore::lyrics::lrc::parse_lrc(SUNG);
        let at = |name: &str| {
            let singers = performed(&lyrics, &[name; 5]);
            signed(15.0, &lyrics, Some(&singers), false).remove(0)
        };
        let page = 1840.0 * 0.065..1840.0 * LEFT_HALF + 0.5;
        let (_, _, size, short) = at("Ana");
        assert_eq!(size, 1000.0 * SIGNATURE_SIZE);
        let long = at("Ana Wilhelmina Montgomery & The Swimmers");
        let longest = at(&"WMWM ".repeat(16));
        assert!(long.2 < size && long.2 > size * MIN_HEADING, "{}", long.2);
        assert_eq!(longest.2, size * MIN_HEADING);
        for shows in [short, long.3, longest.3] {
            assert!(
                shows.left() >= page.start - 1.0 && shows.right() <= page.end,
                "{shows}"
            );
        }
    }

    fn test_view(player: &crate::player::PlayerState) -> View<'_> {
        View {
            player,
            art: Default::default(),
            next_cover: None,
            show_clock: true,
            lyrics_enabled: true,
            lyrics: LyricsState::Loading,
            singers: None,
            notes: None,
            notes_missing: false,
            now: chrono::Local::now(),
            capture: false,
            motion: true,
            artist_bg: false,
            tint: true,
            skip_buttons: false,
            lyrics_align: LyricsAlign::Left,
            lyrics_flow: crate::config::LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            sizes: TextSizes::default(),
            up_next_size: 1.0,
        }
    }

    #[test]
    fn pen_moves_forward_and_rests_between_words() {
        let glyphs = [(1.0, 0.0, 10.0), (0.8, 10.0, 12.0), (1.5, 12.0, 30.0)];
        let at: Vec<f32> = (0..=20)
            .map(|i| pen_position(&glyphs, i as f32 / 20.0))
            .collect();
        assert!(at.windows(2).all(|w| w[0] <= w[1]), "{at:?}");
        assert_eq!((at[0], at[20]), (0.0, 30.0));
        assert!(stroke(' ', 0.2) > stroke('i', 0.2) * 0.9);
        assert!(stroke('m', 0.7) > stroke('i', 0.2));
        assert_eq!(pen_position(&[], 0.5), 0.0);
    }

    #[test]
    fn letters_appear_from_the_left() {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let mut seen = Vec::new();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let galley = lay_out(ui.painter(), "Folded jolly", 80.0);
            seen = [0.0, 0.25, 0.5, 0.75, 1.0]
                .map(|p| {
                    let part = partly_written(&galley, p, 80.0);
                    let mesh = &part.rows[0].visuals.mesh;
                    assert!(mesh.is_valid());
                    let opaque = mesh.vertices.iter().filter(|v| v.color == INK);
                    let right = |v: f32, w: &Vertex| v.max(w.pos.x);
                    opaque.fold(0.0, right)
                })
                .to_vec();
            let full = &galley.rows[0].visuals.mesh.vertices;
            let end = full.iter().map(|v| v.pos.x).fold(0.0, f32::max);
            assert!((seen[4] - end).abs() < 0.5, "{seen:?} {end}");
        });
        output.textures_delta.clear();
        assert_eq!(seen[0], 0.0);
        assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    }

    #[test]
    fn page_takes_the_hue_of_the_vivid_colour() {
        let (brown, blue) = (
            Color32::from_rgb(60, 40, 38),
            Color32::from_rgb(40, 110, 180),
        );
        assert_eq!(most_vivid(&[brown, blue]), Some(blue));
        assert_eq!(most_vivid(&[]), None);
        let page = paper(brown, Some(blue));
        assert!(page.b() > page.g() && page.g() > page.r(), "{page:?}");
    }

    #[test]
    fn page_keeps_the_ink_readable() {
        let check = |page: Color32| {
            assert!(contrast(INK, page) >= INK_CONTRAST);
            let note = mix(INK, page, notes::TEXT_INK);
            assert!(contrast(note, page) >= 4.5, "{page:?}");
        };
        for average in [
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(250, 220, 40),
            Color32::from_rgb(40, 200, 120),
            Color32::from_rgb(220, 40, 60),
        ] {
            for vivid in [None, Some(Color32::from_rgb(255, 255, 0))] {
                check(paper(average, vivid));
            }
        }
        check(PLAIN_PAPER);
    }

    /// The page `ENCORE_HANDWRITTEN_NOTES` asks for.
    fn snapshot_notes(which: &str, lyrics: &LyricsState) -> Page {
        let sung = match lyrics {
            LyricsState::Found(lyrics) => singers::sung(lyrics).len(),
            _ => 0,
        };
        let sentences =
            |text: &[&str]| -> Vec<String> { text.iter().map(|s| (*s).into()).collect() };
        let note = |line: usize, lemma: &str, text: &[&str]| Note {
            line,
            lemma: lemma.into(),
            text: vec![sentences(text)],
            verified: false,
            votes: 0,
        };
        let last = sung.saturating_sub(1);
        let short = vec![
            note(
                1,
                "I kept your letter in my coat",
                &[
                    "The coat returns from the opening song of the album, where it hung unworn \
                     by the door.",
                    "Carrying the letter in it, unread, turns a keepsake into a weight: the \
                     singer can neither answer it nor put it down.",
                ],
            ),
            note(
                last,
                "Écoute encore, the slow refrain",
                &[
                    "“Écoute encore” is French for “listen again”.",
                    "The band plays the refrain once more after these words, at half the speed.",
                ],
            ),
        ];
        let sentence = "The coat returns from the opening song of the album, where it hung \
                        unworn by the door for a whole winter, and carrying the letter in it, \
                        unread, turns a keepsake into a weight that the singer can neither \
                        answer nor put down, which is why every verse from here on begins with \
                        a journey: to the station, to the harbour, to a house with its shutters \
                        closed, and in the end to the same door with the same empty hook.";
        let lemma = "I kept your letter in my coat, folded small, and carried it…";
        let long = [1, last].map(|line| note(line, lemma, &[sentence, "He never says why."]));
        let about = vec![
            sentences(&[
                "Written over a single winter, the song closes the first half of the record and \
                 is its quietest moment.",
                "A piano recorded in an empty school hall carries almost all of it; the strings \
                 enter only once the letter is mentioned.",
            ]),
            sentences(&[
                "In interviews the singer has called it an apology that arrived too late, and \
                 has declined to say to whom.",
                "The refrain borrows its melody from a lullaby her grandmother sang, slowed \
                 until it is hardly recognisable.",
            ]),
        ];
        let (about, notes) = match which {
            "note" => (vec![], short),
            "long" => (vec![], long.into()),
            "about" => (about, vec![]),
            "both" => (about, short),
            other => panic!("no notes are named {other:?}"),
        };
        Page {
            id: 1,
            url: Some("https://genius.com/a-lyrics".into()),
            about,
            notes,
        }
    }

    /// Keeps the pointer in one place.
    struct PointerAt(Pos2);

    impl egui::Plugin for PointerAt {
        fn debug_name(&self) -> &'static str {
            "pointer"
        }

        fn input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
            input.events.push(egui::Event::PointerMoved(self.0));
        }
    }

    /// Renders the layout to the PNG named by `ENCORE_HANDWRITTEN_SNAPSHOT`, with the cover from
    /// the image file `ENCORE_HANDWRITTEN_COVER`, at `ENCORE_HANDWRITTEN_FRAME`
    /// (`<width>x<height>`). `ENCORE_HANDWRITTEN_CASE` is `long`, `plain`, `none`, `loading`,
    /// `untinted`, `still` (without motion) or `large` (with large text and the Up next card).
    /// `ENCORE_HANDWRITTEN_AT` lists playback positions in seconds, separated by commas; each
    /// after the first goes to a file numbered by its place. The first line is sung at
    /// `ENCORE_HANDWRITTEN_FIRST` seconds, 10 by default, and lines are
    /// `ENCORE_HANDWRITTEN_INTERVAL` seconds apart, 5 by default.
    /// `ENCORE_HANDWRITTEN_FONT` is a font list entry, `ENCORE_HANDWRITTEN_TITLE` a title, which
    /// decides the drawings, `ENCORE_HANDWRITTEN_ARTIST` an artist and
    /// `ENCORE_HANDWRITTEN_WRITING` is `ahead`, `highlight` or `live`.
    /// `ENCORE_HANDWRITTEN_SINGERS` lists performers separated by `|`, who take turns every two
    /// sung lines and sign the page in place of the artist; an empty name is the artist's turn.
    /// `ENCORE_HANDWRITTEN_NOTES` adds notes on the second and the last sung line: `note` short
    /// ones, `long` ones with a long heading and sentence, `about` the About text alone and `both`
    /// that and the short ones; with `missing` Genius has none, and drawings take their place.
    /// `ENCORE_HANDWRITTEN_POINTER` (`<x>,<y>`) is where the pointer is, and
    /// `ENCORE_HANDWRITTEN_CAPTURE=on` draws a frame of a clip.
    #[test]
    #[ignore = "needs a GPU"]
    fn handwritten_snapshot() {
        use crate::art::{cover_images, upload};
        use crate::export::render::Renderer;
        use crate::player::{Origin, PlayState, PlayerState};
        use crate::ui::ArtView;
        use std::time::Duration;

        let env = |name: &str| std::env::var(format!("ENCORE_HANDWRITTEN_{name}")).ok();
        let out: std::path::PathBuf = env("SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("handwritten.png"), Into::into);
        let frame = env("FRAME").unwrap_or_else(|| "1920x1080".into());
        let (w, h) = frame.split_once('x').expect("<width>x<height>");
        let (w, h): (u32, u32) = (w.parse().expect("width"), h.parse().expect("height"));
        let case = env("CASE").unwrap_or_default();
        let song = |title: &str, artist: &str| SongInfo {
            id: 1,
            file: format!("{title}.flac"),
            title: title.into(),
            artist: artist.into(),
            album: "Album".into(),
            duration: Some(Duration::from_secs(100)),
            origin: Origin::Mpd,
        };
        let lines: &[&str] = if case == "long" {
            &[
                "I have been walking around this city since the lights went out on Sunday",
                "and nobody asked me",
                "whether the letters that I folded in my coat were ever going to find you",
                "or where I would be sleeping",
            ]
        } else {
            &[
                "Folded small, it’s all I know",
                "I kept your letter in my coat",
                "Would you call me by my name?",
                "If the morning never came",
                "",
                "Quiet nights and miles of rain",
                "Écoute encore, the slow refrain",
                "",
            ]
        };
        let lyrics = match case.as_str() {
            "plain" => LyricsState::Found(Arc::new(Lyrics::Plain(
                lines.iter().map(|l| (*l).to_owned()).collect(),
            ))),
            "none" => LyricsState::NotFound,
            "loading" => LyricsState::Loading,
            _ => {
                let seconds = |name: &str, usual: f64| {
                    env(name).map_or(usual, |s| s.parse().expect("seconds"))
                };
                let (first, interval) = (seconds("FIRST", 10.0), seconds("INTERVAL", 5.0));
                let line = |i: usize| encore::lyrics::LyricLine {
                    time: Duration::from_secs_f64(first + i as f64 * interval),
                    text: lines[i % lines.len()].to_owned(),
                };
                let lines = (0..lines.len() * 2).map(line).collect();
                LyricsState::Found(Arc::new(Lyrics::Synced(lines)))
            }
        };
        let singers = match (&lyrics, env("SINGERS")) {
            (LyricsState::Found(lyrics), Some(names)) if lyrics.is_synced() => {
                let names: Vec<_> = names.split('|').collect();
                let turns: Vec<_> = (0..)
                    .flat_map(|i| [names[i % names.len()]; 2])
                    .take(singers::sung(lyrics).len())
                    .collect();
                Some(performed(lyrics, &turns))
            }
            _ => None,
        };
        let notes = env("NOTES");
        let notes_missing = notes.as_deref() == Some("missing");
        let notes = notes
            .filter(|_| !notes_missing)
            .map(|which| snapshot_notes(&which, &lyrics));
        let at: Vec<f64> = env("AT")
            .unwrap_or_else(|| "17".into())
            .split(',')
            .map(|s| s.parse().expect("seconds"))
            .collect();
        let player = |at: f64| {
            let title = env("TITLE").unwrap_or_else(|| "Je te laisserai des mots".into());
            let artist = env("ARTIST").unwrap_or_else(|| "Pop Smoke, Lil Baby, DaBaby".into());
            let current = song(&title, &artist);
            let at = Duration::from_secs_f64(at);
            let mut player = PlayerState::snapshot(current, at, PlayState::Paused);
            player.next = Some(song("Pray For Me", "The Weeknd"));
            player
        };

        let mut r = Renderer::new([w, h]).expect("renderer");
        if let Some(at) = env("POINTER") {
            let (x, y) = at.split_once(',').expect("<x>,<y>");
            let at = [x, y].map(|v| v.parse().expect("points"));
            r.ctx().add_plugin(PointerAt(at.into()));
        }
        let font = env("FONT").map_or_else(Default::default, |entry| {
            let spec = crate::ui::fonts::FontSpec::parse(&entry, None);
            crate::ui::fonts::resolve(&spec).expect("display font")
        });
        crate::ui::fonts::TextLook {
            font,
            ..Default::default()
        }
        .install(r.ctx());
        let art = env("COVER").map(|path| {
            let image = image::open(path).expect("cover");
            let song = player(0.0).current.expect("song");
            upload(r.ctx(), &song.file, cover_images(image, None))
        });
        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 3, 14, 12, 34, 0)
            .single()
            .expect("date");
        let mut time = 0.0;
        for (n, &at) in at.iter().enumerate() {
            let player = player(at);
            let mut pixels = Vec::new();
            // Long enough for the clock and the Up next card to settle.
            for _ in 0..if n == 0 { 36 } else { 1 } {
                time += 1.0 / 30.0;
                let px = r
                    .render_frame(time, 1.0 / 30.0, |ui| {
                        let view = View {
                            art: ArtView {
                                current: art.as_ref(),
                                fade: 1.0,
                                ..Default::default()
                            },
                            lyrics: lyrics.clone(),
                            singers: singers.as_ref(),
                            notes: notes.as_ref(),
                            notes_missing,
                            now,
                            capture: env("CAPTURE").as_deref() == Some("on"),
                            motion: case != "still",
                            tint: case != "untinted",
                            sizes: if case == "large" {
                                TextSizes {
                                    title: 2.0,
                                    artist: 2.0,
                                    lyrics: 1.5,
                                    clock: 2.0,
                                }
                            } else {
                                TextSizes::default()
                            },
                            up_next_size: if case == "large" { 2.0 } else { 1.0 },
                            lyrics_writing: match env("WRITING").as_deref() {
                                Some("live") => LyricsWriting::Live,
                                Some("highlight") => LyricsWriting::Highlight,
                                _ => LyricsWriting::Ahead,
                            },
                            ..test_view(&player)
                        };
                        draw(ui, &view);
                    })
                    .expect("frame");
                pixels = px.to_vec();
            }
            let out = match n {
                0 => out.clone(),
                n => out.with_extension(format!("{n}.png")),
            };
            image::RgbaImage::from_raw(w, h, pixels)
                .expect("image")
                .save(out)
                .expect("save");
        }
    }
}
